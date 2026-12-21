use std::sync::Arc;

use tiny_skia::{Color, Pixmap, Rect};
use wolf_data::{DataError, Database, Map, PageTrigger, Project, StartPos, TileSet};
use wolf_vm::{Channel, ChoiceResult, Ctx, Dbs, Host, Keys, PictureCmd, SoundCmd, Step, Transfer, Vars, Vm};

use crate::camera;
use crate::charachip::CharSheet;
use crate::events::{self, Event};
use crate::files::Files;
use crate::images::Images;
use crate::input::{Buttons, Dir};
use crate::message::Dialog;
use crate::picture::Pictures;
use crate::player::Player;
use crate::scene::{Draw, Region, Scene, rasterize};
use crate::sound::SoundQueue;
use crate::text::Fonts;
use crate::tilemap::TileMap;

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("map {0} is not set in the system database")]
    MapNotSet(u32),
    #[error("map file not found: {0}")]
    MapMissing(String),
    #[error("map uses tileset {0}, which does not exist")]
    TilesetMissing(u32),
    #[error(transparent)]
    Data(#[from] DataError),
}

/// How a session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOptions {
    pub start: StartPos,
    /// Hero chip path under `Data/`; `None` draws a marker.
    pub hero: Option<String>,
    /// Game resolution in pixels.
    pub screen: (u32, u32),
}

/// Hero frames cut from its sheet, `dir * 3 + column`.
struct HeroGfx {
    frames: Vec<Region>,
}

/// What events reach through the VM: files, pictures, windows and requests the
/// runtime applies after the VM has run.
struct Stage {
    files: Box<dyn Files>,
    images: Images,
    fonts: Fonts,
    pictures: Pictures,
    dialog: Dialog,
    keys: Keys,
    pressed: Keys,
    transfers: Vec<Transfer>,
    quit: bool,
    sounds: SoundQueue,
}

impl Host for Stage {
    fn keys(&self) -> Keys {
        self.keys
    }
    fn keys_pressed(&self) -> Keys {
        self.pressed
    }
    fn picture(&mut self, cmd: PictureCmd) {
        self.pictures.apply(&cmd, self.files.as_ref(), &mut self.images, &self.fonts);
    }
    fn picture_info(&self, num: i32, field: u32) -> i32 {
        self.pictures.info(num, field)
    }
    fn message(&mut self, text: String) {
        self.dialog.open_message(&text, &self.fonts);
    }
    fn message_open(&self) -> bool {
        self.dialog.message_open()
    }
    fn choices(&mut self, items: Vec<String>, cancel: bool) {
        self.dialog.open_choices(&items, cancel, &self.fonts);
    }
    fn choice_result(&mut self) -> Option<ChoiceResult> {
        self.dialog.take_result()
    }
    fn transfer(&mut self, t: Transfer) {
        self.transfers.push(t);
    }
    fn quit(&mut self) {
        self.quit = true;
    }
    fn sound(&mut self, cmd: SoundCmd) {
        self.sounds.push(cmd);
    }
    fn sound_position(&self, channel: Channel) -> i32 {
        self.sounds.position(channel)
    }
}

/// A running game: the current map, the hero walking on it and the events of
/// the map and the project.
pub struct Runtime {
    tiles: TileMap,
    player: Player,
    hero: Option<HeroGfx>,
    screen: (u32, u32),
    tick: u64,
    vm: Vm,
    stage: Stage,
    events: Vec<Event>,
    map_id: u32,
    /// Needed to load other maps; `None` for a runtime built from a single map.
    project: Option<Project>,
    prev_keys: Keys,
}

fn load_map<'p>(project: &'p Project, files: &dyn Files, id: u32) -> Result<(Map, &'p TileSet), RuntimeError> {
    let path = project.map_file(id).ok_or(RuntimeError::MapNotSet(id))?;
    let bytes = files.read(path).ok_or_else(|| RuntimeError::MapMissing(path.to_string()))?;
    let map = Map::from_bytes(&bytes)?;
    let tileset = project.tilesets.get(map.tileset_id as usize).ok_or(RuntimeError::TilesetMissing(map.tileset_id))?;
    tracing::info!(map = id, path, w = map.width, h = map.height, "map loaded");
    Ok((map, tileset))
}

/// The keys events see for the buttons held now.
fn keys_of(buttons: Buttons) -> Keys {
    let pairs = [
        (Buttons::UP, Keys::UP),
        (Buttons::DOWN, Keys::DOWN),
        (Buttons::LEFT, Keys::LEFT),
        (Buttons::RIGHT, Keys::RIGHT),
        (Buttons::CONFIRM, Keys::CONFIRM),
        (Buttons::CANCEL, Keys::CANCEL),
        (Buttons::MENU, Keys::CANCEL),
        (Buttons::SHIFT, Keys::SUB),
    ];
    pairs.iter().filter(|(b, _)| buttons.contains(*b)).fold(Keys::empty(), |k, (_, key)| k | *key)
}

impl Runtime {
    /// Starts on `opts.start` of `project`, reading files through `files`.
    pub fn new(files: Box<dyn Files>, project: &Project, opts: &RuntimeOptions) -> Result<Runtime, RuntimeError> {
        let (map, tileset) = load_map(project, files.as_ref(), opts.start.map)?;
        let mut rt = Runtime::from_map(files, &map, tileset, opts);
        rt.vm = Vm::new(project);
        rt.project = Some(project.clone());
        rt.vm.map_sounds(opts.start.map, &mut rt.stage);
        Ok(rt)
    }

    /// Starts on an already loaded map, with no common events and empty databases.
    pub fn from_map(files: Box<dyn Files>, map: &Map, tileset: &TileSet, opts: &RuntimeOptions) -> Runtime {
        let mut images = Images::default();
        let tiles = TileMap::new(map, tileset, files.as_ref(), &mut images);
        let hero = opts.hero.as_deref().and_then(|path| images.get(files.as_ref(), path)).and_then(cut_hero);
        let player = Player::new(opts.start.x as i32, opts.start.y as i32, tiles.tile_size());
        let empty = || Database { types: vec![] };
        let vm = Vm::with_parts(Vars::new(Dbs { user: empty(), changeable: empty(), system: empty() }), vec![]);
        let stage = Stage {
            files,
            images,
            fonts: Fonts::empty(),
            pictures: Pictures::default(),
            dialog: Dialog::default(),
            keys: Keys::empty(),
            pressed: Keys::empty(),
            transfers: Vec::new(),
            quit: false,
            sounds: SoundQueue::default(),
        };
        Runtime {
            tiles,
            player,
            hero,
            screen: opts.screen,
            tick: 0,
            vm,
            stage,
            events: events::load(map),
            map_id: opts.start.map,
            project: None,
            prev_keys: Keys::empty(),
        }
    }

    /// Fonts for text pictures and windows; without them no text is drawn.
    pub fn set_fonts(&mut self, fonts: Fonts) {
        self.stage.fonts = fonts;
    }

    /// Game resolution in pixels.
    pub fn screen(&self) -> (u32, u32) {
        self.screen
    }

    pub fn hero_tile(&self) -> (i32, i32) {
        self.player.tile()
    }

    /// The event interpreter, with the game's variables.
    pub fn vm_mut(&mut self) -> &mut Vm {
        &mut self.vm
    }

    pub fn pictures(&self) -> &Pictures {
        &self.stage.pictures
    }

    pub fn message_open(&self) -> bool {
        self.stage.dialog.message_open()
    }

    /// Sounds to start or stop, in order; the host plays them.
    pub fn drain_sounds(&mut self) -> Vec<SoundCmd> {
        self.stage.sounds.drain()
    }

    /// An event asked to end the game.
    pub fn quit_requested(&self) -> bool {
        self.stage.quit
    }

    /// True while an event, a message or a choice holds the hero in place.
    fn busy(&self, common_blocking: bool) -> bool {
        common_blocking || self.stage.dialog.is_open() || self.events.iter().any(|e| e.thread.is_some() && e.blocking)
    }

    /// Advances the game by one tick (1/60 s).
    pub fn update(&mut self, buttons: Buttons) {
        self.tick += 1;
        let keys = keys_of(buttons);
        let mut pressed = keys - self.prev_keys;
        self.prev_keys = keys;
        self.stage.sounds.tick();
        if self.stage.dialog.input(pressed) {
            pressed.remove(Keys::CONFIRM | Keys::CANCEL);
        }
        if let Some(ui) = self.stage.dialog.take_sound() {
            let row = self.vm.vars.num(&Ctx::default(), 9_000_000 + ui.system_var());
            if let Some(cmd) = self.vm.list_se(row) {
                self.stage.sounds.push(cmd);
            }
        }
        self.stage.keys = keys;
        self.stage.pressed = pressed;

        let map = self.map_id;
        let common_blocking = self.vm.tick_common(&mut self.stage, map);
        events::refresh(&mut self.events, &mut self.vm.vars, map);
        if !self.busy(common_blocking) {
            self.start_triggered(pressed.contains(Keys::CONFIRM));
        }
        for ev in &mut self.events {
            if ev.page().is_some_and(|p| p.trigger == PageTrigger::Parallel) {
                ev.start(map);
            }
        }
        self.run_events();
        for t in std::mem::take(&mut self.stage.transfers) {
            self.transfer(t);
        }
        self.stage.pictures.update();

        if !self.busy(common_blocking) {
            let was_moving = self.player.moving();
            let (tiles, events) = (&self.tiles, &self.events);
            self.player.update(buttons.direction(), |x, y| tiles.blocked(x, y) || events::blocks(events, x, y));
            if was_moving && !self.player.moving() {
                self.touch(self.player.tile());
            } else if !self.player.moving()
                && let Some(dir) = buttons.direction()
            {
                let (x, y) = self.player.tile();
                let (dx, dy) = dir.delta();
                self.touch((x + dx, y + dy));
            }
        }
    }

    /// Starts the first auto page, or the confirm page the hero faces or stands on.
    fn start_triggered(&mut self, confirm: bool) {
        let map = self.map_id;
        if let Some(ev) = self.events.iter_mut().find(|e| e.page().is_some_and(|p| p.trigger == PageTrigger::Auto)) {
            ev.start(map);
            return;
        }
        if confirm {
            let (x, y) = self.player.tile();
            let (dx, dy) = self.player.dir().delta();
            let facing = (x + dx, y + dy);
            let hit = |e: &&mut Event| {
                ((e.x, e.y) == facing || (e.x, e.y) == (x, y)) && e.page().is_some_and(|p| p.trigger == PageTrigger::Confirm)
            };
            if let Some(ev) = self.events.iter_mut().find(hit) {
                ev.start(map);
            }
        }
    }

    /// Starts a touch page on `tile`, which the hero stepped on or bumped into.
    fn touch(&mut self, tile: (i32, i32)) {
        let map = self.map_id;
        let touch = |t: PageTrigger| matches!(t, PageTrigger::HeroTouch | PageTrigger::EventTouch);
        if let Some(ev) = self.events.iter_mut().find(|e| (e.x, e.y) == tile && e.page().is_some_and(|p| touch(p.trigger))) {
            ev.start(map);
            self.run_events();
        }
    }

    fn run_events(&mut self) {
        for ev in &mut self.events {
            if let Some(th) = &mut ev.thread
                && self.vm.run(th, &mut self.stage) == Step::Done
            {
                ev.thread = None;
            }
        }
    }

    fn transfer(&mut self, t: Transfer) {
        if t.target != -1 {
            match self.events.iter_mut().find(|e| i64::from(e.id) == i64::from(t.target)) {
                Some(ev) => (ev.x, ev.y) = (t.x, t.y),
                None => tracing::debug!(event = t.target, "transfer of an event not on this map"),
            }
            return;
        }
        if t.map >= 0 && t.map as u32 != self.map_id {
            let Some(project) = &self.project else {
                tracing::warn!(map = t.map, "transfer to another map without a project");
                return;
            };
            match load_map(project, self.stage.files.as_ref(), t.map as u32) {
                Ok((map, tileset)) => {
                    self.tiles = TileMap::new(&map, tileset, self.stage.files.as_ref(), &mut self.stage.images);
                    self.events = events::load(&map);
                    self.map_id = t.map as u32;
                    self.vm.map_sounds(self.map_id, &mut self.stage);
                }
                Err(e) => {
                    tracing::warn!(map = t.map, error = %e, "transfer failed");
                    return;
                }
            }
        }
        self.player = Player::new(t.x, t.y, self.tiles.tile_size());
    }

    /// Draws the current frame into `target` (expected at [`Runtime::screen`] size).
    /// Draws the frame on the CPU; the host draws [`Runtime::scene`] on the GPU instead.
    pub fn render(&mut self, target: &mut Pixmap) {
        let mut scene = Scene::default();
        self.scene(&mut scene);
        target.fill(Color::BLACK);
        rasterize(&scene, target);
    }

    /// Describes the frame: map, events, hero, pictures and windows, back to front.
    pub fn scene(&mut self, target: &mut Scene) {
        target.clear();
        target.size = self.screen;
        let tile = self.tiles.tile_size() as i32;
        let (hx, hy) = self.player.pixel_pos();
        let (mw, mh) = self.tiles.size();
        let map_px = (mw * tile as u32, mh * tile as u32);
        let screen = self.screen;
        let origin = camera::origin((hx + tile / 2, hy + tile / 2), map_px, screen);
        self.tiles.draw(target, origin, self.tick);
        self.draw_events(target, origin, tile);
        let (sx, sy) = (origin.0 + hx, origin.1 + hy);
        match &self.hero {
            Some(gfx) => {
                let img = &gfx.frames[self.player.dir() as usize * 3 + self.player.frame() as usize];
                let (fw, fh) = (img.w as i32, img.h as i32);
                let (x, y) = (sx + tile / 2 - fw / 2, sy + tile - fh);
                target.image(img.clone(), x, y);
            }
            None => {
                let inset = tile as f32 / 4.0;
                if let Some(rect) = Rect::from_xywh(sx as f32 + inset, sy as f32 + inset, inset * 2.0, inset * 2.0) {
                    target.push(Draw::Fill { rect, color: [255, 64, 64, 255] });
                }
            }
        }
        self.stage.pictures.draw(target);
        self.stage.dialog.draw(target);
    }

    /// Event graphics, cut from their character sheets like the hero's.
    fn draw_events(&mut self, target: &mut Scene, origin: (i32, i32), tile: i32) {
        for ev in &self.events {
            let Some(page) = ev.page().filter(|p| !p.graphic.is_empty()) else { continue };
            let Some(sheet) = self.stage.images.get(self.stage.files.as_ref(), &page.graphic) else { continue };
            let (fx, fy, fw, fh) = CharSheet::new(sheet.width(), sheet.height()).frame_rect(page.dir, page.frame);
            if fw == 0 || fh == 0 || fx + fw > sheet.width() || fy + fh > sheet.height() {
                continue;
            }
            let frame = Region { image: Arc::clone(sheet), x: fx, y: fy, w: fw, h: fh };
            let x = origin.0 + ev.x * tile + tile / 2 - fw as i32 / 2;
            let y = origin.1 + ev.y * tile + tile - fh as i32;
            target.image(frame, x, y);
        }
    }
}

fn cut_hero(sheet: &Arc<Pixmap>) -> Option<HeroGfx> {
    let layout = CharSheet::new(sheet.width(), sheet.height());
    let frames = [Dir::Down, Dir::Left, Dir::Right, Dir::Up]
        .into_iter()
        .flat_map(|d| (0..3).map(move |f| layout.frame_rect(d, f)))
        .map(|(x, y, w, h)| {
            (w > 0 && h > 0 && x + w <= sheet.width() && y + h <= sheet.height()).then(|| Region { image: Arc::clone(sheet), x, y, w, h })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(HeroGfx { frames })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tiny_skia::Pixmap;
    use wolf_data::{Map, StartPos, TileSet};

    use wolf_data::{Command, Condition, EventPage, MapEvent, PageTrigger};

    use wolf_vm::SoundCmd;

    use super::{Runtime, RuntimeOptions};
    use crate::Buttons;
    use crate::images::tests::png;

    fn runtime(hero: Option<&str>) -> Runtime {
        runtime_with(hero, vec![])
    }

    fn runtime_with(hero: Option<&str>, events: Vec<MapEvent>) -> Runtime {
        let files = HashMap::from([
            ("base.png".to_string(), png(256, 32, |_, _| [0, 0, 255, 255])),
            ("hero.png".to_string(), png(96, 128, |_, _| [255, 255, 0, 255])),
        ]);
        let ts = TileSet { name: "t".into(), base_image: "base.png".into(), autotiles: vec![], tags: vec![], flags: vec![] };
        let map = Map { tileset_id: 0, width: 4, height: 4, layers: vec![vec![0; 16]], events };
        let opts = RuntimeOptions {
            start: StartPos { map: 0, x: 1, y: 1 },
            hero: hero.map(str::to_string),
            screen: (64, 64),
        };
        Runtime::from_map(Box::new(files), &map, &ts, &opts)
    }

    #[test]
    fn hero_walks_with_buttons() {
        let mut rt = runtime(Some("hero.png"));
        rt.update(Buttons::DOWN);
        for _ in 0..7 {
            rt.update(Buttons::empty());
        }
        assert_eq!(rt.hero_tile(), (1, 2));
    }

    #[test]
    fn renders_map_and_hero() {
        let mut rt = runtime(Some("hero.png"));
        let mut frame = Pixmap::new(64, 64).expect("pixmap");
        rt.render(&mut frame);
        // hero (1,1) is centered: camera clamps, map 128px, screen 64 → origin (-16,-16).
        let px = |x, y| frame.pixel(x, y).map(|c| [c.red(), c.green(), c.blue()]);
        assert_eq!(px(32, 32), Some([255, 255, 0]));
        assert_eq!(px(2, 2), Some([0, 0, 255]));
    }

    #[test]
    fn scene_shares_tileset_image() {
        let mut rt = runtime(Some("hero.png"));
        let mut scene = crate::Scene::default();
        rt.scene(&mut scene);
        assert_eq!(scene.size, (64, 64));
        let images: Vec<_> = scene
            .draws
            .iter()
            .filter_map(|d| match d {
                crate::Draw::Image { region, .. } if region.w == 32 && region.image.width() == 256 => Some(region.image.clone()),
                _ => None,
            })
            .collect();
        assert!(images.len() >= 4, "tiles on screen: {}", images.len());
        assert!(images.iter().all(|i| std::sync::Arc::ptr_eq(i, &images[0])), "tiles copy their image");
    }

    #[test]
    fn missing_hero_graphic_still_renders() {
        let mut rt = runtime(Some("nope.png"));
        let mut frame = Pixmap::new(64, 64).expect("pixmap");
        rt.render(&mut frame);
        rt.update(Buttons::RIGHT);
        assert_eq!(rt.hero_tile(), (2, 1));
    }

    const VAR0: u32 = 2_000_000;
    const VAR1: u32 = 2_000_001;

    fn cmd(code: u32, args: &[u32], strings: &[&str]) -> Command {
        Command { code, args: args.to_vec(), strings: strings.iter().map(|s| s.to_string()).collect(), indent: 0, route: None }
    }

    /// `var = value` (both operands literal, `value + 0`).
    fn set(var: u32, value: u32) -> Command {
        cmd(121, &[var, value, 0, 0x0C], &[])
    }

    /// `var += 1`.
    fn incr(var: u32) -> Command {
        cmd(121, &[var, 1, 0, 0x0C | 1 << 8], &[])
    }

    fn when(var: u32, value: u32) -> Condition {
        Condition { op: 2, var, value }
    }

    fn page(trigger: PageTrigger, conditions: Vec<Condition>, commands: Vec<Command>) -> EventPage {
        EventPage {
            graphic: String::new(),
            direction: 2,
            frame: 1,
            opacity: 255,
            render_mode: 0,
            trigger,
            conditions,
            anim_speed: 0,
            move_speed: 0,
            move_freq: 0,
            move_type: 0,
            flags: 0,
            route_flags: 0,
            route: vec![],
            commands,
            collision: (0, 0),
        }
    }

    fn event(id: u32, x: u32, y: u32, pages: Vec<EventPage>) -> MapEvent {
        MapEvent { id, name: format!("ev{id}"), x, y, pages }
    }

    fn var(rt: &mut Runtime, raw: u32) -> i32 {
        let ctx = wolf_vm::Ctx { ce: None, map: 0, event: None };
        rt.vm_mut().vars.num(&ctx, raw)
    }

    fn ticks(rt: &mut Runtime, n: usize, buttons: Buttons) {
        for _ in 0..n {
            rt.update(buttons);
        }
    }

    #[test]
    fn auto_page_runs_until_its_condition_ends() {
        let ev = event(0, 3, 3, vec![page(PageTrigger::Auto, vec![when(VAR0, 0)], vec![incr(VAR1), set(VAR0, 1)])]);
        let mut rt = runtime_with(None, vec![ev]);
        ticks(&mut rt, 5, Buttons::empty());
        assert_eq!((var(&mut rt, VAR0), var(&mut rt, VAR1)), (1, 1));
    }

    #[test]
    fn last_page_whose_conditions_hold_is_active() {
        let pages = vec![
            page(PageTrigger::Parallel, vec![], vec![set(VAR1, 3)]),
            page(PageTrigger::Parallel, vec![when(VAR0, 5)], vec![set(VAR1, 7)]),
        ];
        let mut rt = runtime_with(None, vec![event(0, 3, 3, pages)]);
        ticks(&mut rt, 2, Buttons::empty());
        assert_eq!(var(&mut rt, VAR1), 3);
        let ctx = wolf_vm::Ctx { ce: None, map: 0, event: None };
        rt.vm_mut().vars.set_num(&ctx, VAR0, 5);
        ticks(&mut rt, 2, Buttons::empty());
        assert_eq!(var(&mut rt, VAR1), 7);
    }

    #[test]
    fn confirm_starts_the_facing_event() {
        let ev = event(0, 1, 2, vec![page(PageTrigger::Confirm, vec![], vec![set(VAR0, 1)])]);
        let mut rt = runtime_with(None, vec![ev]);
        ticks(&mut rt, 2, Buttons::empty());
        assert_eq!(var(&mut rt, VAR0), 0);
        ticks(&mut rt, 1, Buttons::CONFIRM);
        ticks(&mut rt, 1, Buttons::empty());
        assert_eq!(var(&mut rt, VAR0), 1);
    }

    #[test]
    fn hero_waits_while_a_message_is_open() {
        let commands = vec![set(VAR0, 1), cmd(101, &[], &["hi"])];
        let ev = event(0, 3, 3, vec![page(PageTrigger::Auto, vec![when(VAR0, 0)], commands)]);
        let mut rt = runtime_with(None, vec![ev]);
        ticks(&mut rt, 1, Buttons::empty());
        assert!(rt.message_open());
        ticks(&mut rt, 10, Buttons::DOWN);
        assert_eq!(rt.hero_tile(), (1, 1));
        ticks(&mut rt, 1, Buttons::CONFIRM);
        ticks(&mut rt, 1, Buttons::empty());
        assert!(!rt.message_open());
        ticks(&mut rt, 10, Buttons::DOWN);
        assert_ne!(rt.hero_tile(), (1, 1));
    }

    #[test]
    fn transfer_moves_the_hero() {
        let commands = vec![set(VAR0, 1), cmd(130, &[0xFFFF_FFFF, 3, 2, 0, 0], &[])];
        let ev = event(0, 3, 3, vec![page(PageTrigger::Auto, vec![when(VAR0, 0)], commands)]);
        let mut rt = runtime_with(None, vec![ev]);
        ticks(&mut rt, 2, Buttons::empty());
        assert_eq!(rt.hero_tile(), (3, 2));
    }

    #[test]
    fn end_game_command_requests_quit() {
        let ev = event(0, 3, 3, vec![page(PageTrigger::Auto, vec![], vec![cmd(175, &[], &[])])]);
        let mut rt = runtime_with(None, vec![ev]);
        assert!(!rt.quit_requested());
        ticks(&mut rt, 1, Buttons::empty());
        assert!(rt.quit_requested());
    }

    #[test]
    fn event_sound_reaches_the_host() {
        let play = cmd(140, &[0x0200_0020, 0, 0, 0, 90, 100], &["SE/a.wav"]);
        let ev = event(0, 3, 3, vec![page(PageTrigger::Auto, vec![when(VAR0, 0)], vec![set(VAR0, 1), play])]);
        let mut rt = runtime_with(None, vec![ev]);
        ticks(&mut rt, 1, Buttons::empty());
        let sounds = rt.drain_sounds();
        assert!(matches!(sounds.as_slice(), [SoundCmd::Play(p)] if p.file == "SE/a.wav" && p.volume == 90), "{sounds:?}");
        assert!(rt.drain_sounds().is_empty());
    }

    #[test]
    fn choice_cursor_plays_system_se() {
        use wolf_data::{Database, DbField, DbRow, DbType, DbValue};
        let empty = || DbType { name: String::new(), description: String::new(), fields: vec![], rows: vec![] };
        let se = DbType {
            name: String::new(),
            description: String::new(),
            fields: vec![DbField { name: "file".into(), is_string: true }],
            rows: vec![DbRow { name: String::new(), values: vec![DbValue::Str("SE/cursor.mp3".into())] }],
        };
        let commands = vec![set(VAR0, 1), cmd(102, &[0x02], &["a", "b"])];
        let ev = event(0, 3, 3, vec![page(PageTrigger::Auto, vec![when(VAR0, 0)], commands)]);
        let mut rt = runtime_with(None, vec![ev]);
        rt.vm_mut().vars.dbs.system = Database { types: vec![empty(), empty(), empty(), se] };
        ticks(&mut rt, 1, Buttons::empty());
        assert!(rt.drain_sounds().is_empty());
        ticks(&mut rt, 1, Buttons::DOWN);
        let sounds = rt.drain_sounds();
        assert!(matches!(sounds.as_slice(), [SoundCmd::Play(p)] if p.file == "SE/cursor.mp3"), "{sounds:?}");
    }

    #[test]
    fn reference_game_title_shows_pictures() {
        let Ok(root) = std::env::var("WOLF_TEST_EXTRACTED") else { return };
        let fs = wolf_vfs::GameFs::open(std::path::Path::new(&root)).expect("open game");
        let project = wolf_data::Project::load(|p| crate::Files::read(&fs, p)).expect("project");
        let opts = RuntimeOptions { start: project.start().expect("start"), hero: None, screen: (640, 480) };
        let mut rt = Runtime::new(Box::new(fs), &project, &opts).expect("runtime");
        let mut frame = Pixmap::new(640, 480).expect("pixmap");
        for _ in 0..600 {
            rt.update(Buttons::empty());
        }
        rt.render(&mut frame);
        assert!(!rt.pictures().is_empty(), "no picture shown after 600 ticks");
    }

    #[test]
    fn reference_game_title_plays_bgm() {
        let Ok(root) = std::env::var("WOLF_TEST_EXTRACTED") else { return };
        let fs = wolf_vfs::GameFs::open(std::path::Path::new(&root)).expect("open game");
        let project = wolf_data::Project::load(|p| crate::Files::read(&fs, p)).expect("project");
        let opts = RuntimeOptions { start: project.start().expect("start"), hero: None, screen: (640, 480) };
        let mut rt = Runtime::new(Box::new(fs), &project, &opts).expect("runtime");
        let mut sounds = Vec::new();
        for _ in 0..600 {
            rt.update(Buttons::empty());
            sounds.extend(rt.drain_sounds());
        }
        let bgm = sounds.iter().find_map(|s| match s {
            SoundCmd::Play(p) if p.channel == wolf_vm::Channel::Bgm => Some(p.file.clone()),
            _ => None,
        });
        assert!(bgm.is_some(), "no BGM after 600 ticks: {sounds:?}");
    }
}
