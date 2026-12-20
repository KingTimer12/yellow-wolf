//! Sound commands (event command 140, map BGM/BGS, list sounds), resolved against the
//! system database so the runtime only sees file names and numbers.

use wolf_data::{Command, DbValue};

use crate::host::Host;
use crate::interp::Vm;
use crate::text::expand;
use crate::value::DbKind;
use crate::vars::Ctx;

/// Where a sound plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Music, looping; one at a time.
    Bgm,
    /// Ambient loop; one at a time.
    Bgs,
    /// One-shot effect; any number at once.
    Se,
}

/// A sound to start, with every value resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    pub channel: Channel,
    /// Path relative to `Data/`, as the game names it.
    pub file: String,
    /// Percent, volume correction (system vars 100..=102) already applied. May exceed 100.
    pub volume: i32,
    /// Playback speed percent.
    pub tempo: i32,
    /// Loop start in milliseconds (BGM / BGS).
    pub loop_ms: i32,
    /// Where playback starts, in milliseconds.
    pub start_ms: i32,
    /// Fade-in frames (BGM / BGS).
    pub fade: u32,
    /// Frames to wait before playing (SE).
    pub delay: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundCmd {
    Play(Play),
    /// Stop the channel, fading out over `fade` frames.
    Stop { channel: Channel, fade: u32 },
}

/// System database tables.
const SYS_MAPS: u32 = 0;
const SYS_VAR: u32 = 9_000_000;
const SYS_STR: u32 = 9_900_000;

impl Channel {
    fn list(self) -> u32 {
        match self {
            Channel::Bgm => 1,
            Channel::Bgs => 2,
            Channel::Se => 3,
        }
    }
    /// Volume correction system variable.
    fn correction(self) -> u32 {
        match self {
            Channel::Bgm => 100,
            Channel::Bgs => 101,
            Channel::Se => 102,
        }
    }
    /// "Now playing" system variables (volume, tempo) and string (file), for looping channels.
    fn now_playing(self) -> Option<(u32, u32, u32)> {
        match self {
            Channel::Bgm => Some((95, 96, 33)),
            Channel::Bgs => Some((97, 98, 34)),
            Channel::Se => None,
        }
    }
    fn slot(self) -> usize {
        usize::from(self == Channel::Bgs)
    }
}

impl Vm {
    fn sys_int(&self, ty: u32, row: u32, field: u32) -> Option<i32> {
        match self.vars.dbs.get(DbKind::System, ty, row, field)? {
            DbValue::Int(v) => Some(*v),
            DbValue::Str(_) => None,
        }
    }
    fn sys_str(&self, ty: u32, row: u32, field: u32) -> Option<&str> {
        match self.vars.dbs.get(DbKind::System, ty, row, field)? {
            DbValue::Str(s) => Some(s),
            DbValue::Int(_) => None,
        }
    }

    /// Row `num` of the channel's sound list; `None` when it is missing or has no file.
    fn list_play(&self, channel: Channel, num: i32) -> Option<Play> {
        let row = u32::try_from(num).ok()?;
        let ty = channel.list();
        let file = self.sys_str(ty, row, 0).filter(|f| !f.is_empty())?.to_owned();
        let pct = |v: Option<i32>| match v.unwrap_or(0) {
            0 => 100,
            v => v,
        };
        let loop_ms = if channel == Channel::Se { 0 } else { self.sys_int(ty, row, 3).unwrap_or(0) };
        Some(Play {
            channel,
            file,
            volume: pct(self.sys_int(ty, row, 1)),
            tempo: pct(self.sys_int(ty, row, 2)),
            loop_ms,
            start_ms: 0,
            fade: 0,
            delay: 0,
        })
    }

    /// Play list row `num`, or stop the channel when `num` is negative or the row is empty
    /// (an empty SE row plays nothing).
    fn list_cmd(&mut self, channel: Channel, num: i32, start_ms: i32, frames: u32) -> Option<(SoundCmd, i32)> {
        if num >= 0
            && let Some(mut p) = self.list_play(channel, num)
        {
            p.start_ms = start_ms;
            set_frames(&mut p, frames);
            return Some((SoundCmd::Play(p), num));
        }
        if num >= 0 {
            self.vars.log_once(format!("sound-list-{channel:?}-{num}"), || format!("{channel:?} list row {num} has no file"));
        }
        (channel != Channel::Se).then_some((SoundCmd::Stop { channel, fade: frames }, -1))
    }

    /// Event command 140.
    pub(crate) fn sound_command(&mut self, cmd: &Command, ctx: &Ctx, host: &mut dyn Host) {
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        let word = arg(0);
        let (process, channel, source) = (word & 0x0F, (word >> 4) & 0x0F, word >> 24);
        let channel = match channel {
            0 => Channel::Bgm,
            1 => Channel::Bgs,
            2 => Channel::Se,
            other => {
                self.vars.log_once(format!("sound-ch-{other}"), || format!("sound: channel {other} not supported"));
                return;
            }
        };
        if process != 0 {
            self.vars.log_once(format!("sound-proc-{process}"), || format!("sound: preload / free ({process}) ignored"));
            return;
        }
        let frames = u32::try_from(self.vars.num(ctx, arg(1))).unwrap_or(0);
        let start_ms = self.vars.num(ctx, arg(3));
        let resolved = match source {
            0 => self.list_cmd(channel, ((word >> 8) & 0xFFFF) as i32, start_ms, frames),
            1 => {
                let num = self.vars.num(ctx, arg(2));
                self.list_cmd(channel, num, start_ms, frames)
            }
            2 => {
                let file = expand(cmd.strings.first().map_or("", String::as_str), &mut self.vars, ctx);
                if file.is_empty() {
                    (channel != Channel::Se).then_some((SoundCmd::Stop { channel, fade: frames }, -1))
                } else {
                    let loop_ms = if channel == Channel::Se { 0 } else { self.vars.num(ctx, arg(6)) };
                    let mut p = Play {
                        channel,
                        file,
                        volume: self.vars.num(ctx, arg(4)),
                        tempo: self.vars.num(ctx, arg(5)),
                        loop_ms,
                        start_ms,
                        fade: 0,
                        delay: 0,
                    };
                    set_frames(&mut p, frames);
                    Some((SoundCmd::Play(p), -1))
                }
            }
            _ => Some((SoundCmd::Stop { channel, fade: frames }, -1)),
        };
        if let Some((cmd, num)) = resolved {
            self.emit_sound(cmd, num, ctx, host);
        }
    }

    /// Apply the volume correction, record what plays, and hand the command to the host.
    fn emit_sound(&mut self, mut cmd: SoundCmd, list_num: i32, ctx: &Ctx, host: &mut dyn Host) {
        let channel = match &cmd {
            SoundCmd::Play(p) => p.channel,
            SoundCmd::Stop { channel, .. } => *channel,
        };
        if let Some((vol_var, tempo_var, file_str)) = channel.now_playing() {
            match &cmd {
                SoundCmd::Play(p) => {
                    self.vars.set_num(ctx, SYS_VAR + vol_var, p.volume);
                    self.vars.set_num(ctx, SYS_VAR + tempo_var, p.tempo);
                    self.vars.set_text(ctx, SYS_STR + file_str, p.file.clone());
                }
                SoundCmd::Stop { .. } => self.vars.set_text(ctx, SYS_STR + file_str, String::new()),
            }
            self.playing[channel.slot()] = list_num;
        }
        if let SoundCmd::Play(p) = &mut cmd {
            let correction = self.vars.num(ctx, SYS_VAR + channel.correction());
            p.volume = p.volume.saturating_mul(correction) / 100;
        }
        host.sound(cmd);
    }

    /// The BGM and BGS map `map` sets in the map settings table. -1 and -2 keep what plays,
    /// -3 plays the file column, others play that list row.
    pub fn map_sounds(&mut self, map: u32, host: &mut dyn Host) {
        let ctx = Ctx { map, ..Ctx::default() };
        for (channel, field, file_field) in [(Channel::Bgm, 1, 5), (Channel::Bgs, 2, 6)] {
            let Some(num) = self.sys_int(SYS_MAPS, map, field) else { continue };
            let resolved = match num {
                -3 => match self.sys_str(SYS_MAPS, map, file_field) {
                    Some(f) if !f.is_empty() => {
                        let p = Play { channel, file: f.to_owned(), volume: 100, tempo: 100, loop_ms: 0, start_ms: 0, fade: 0, delay: 0 };
                        Some((SoundCmd::Play(p), -1))
                    }
                    _ => None,
                },
                n if n >= 0 => self.list_cmd(channel, n, 0, 0),
                _ => None,
            };
            if let Some((cmd, num)) = resolved {
                self.emit_sound(cmd, num, &ctx, host);
            }
        }
    }

    /// SE list row `num` as a play command (volume correction applied), for engine sounds
    /// such as the choice window's cursor.
    pub fn list_se(&mut self, num: i32) -> Option<SoundCmd> {
        let mut p = self.list_play(Channel::Se, num)?;
        let correction = self.vars.num(&Ctx::default(), SYS_VAR + Channel::Se.correction());
        p.volume = p.volume.saturating_mul(correction) / 100;
        Some(SoundCmd::Play(p))
    }

    /// `SetVariable+` "other" values about sound (and the current map).
    pub(crate) fn sound_info(&mut self, target: u32, ctx: &Ctx, host: &dyn Host) -> i32 {
        match target {
            0 => ctx.map as i32,
            1 => self.playing[0],
            2 => self.playing[1],
            3 => host.sound_position(Channel::Bgm),
            4 => host.sound_position(Channel::Bgs),
            other => {
                self.vars.log_once(format!("setvar+-other-{other}"), || format!("set variable+: value {other} not supported; using 0"));
                0
            }
        }
    }
}

/// Fade for looping channels, delay for effects.
fn set_frames(p: &mut Play, frames: u32) {
    if p.channel == Channel::Se {
        p.delay = frames;
    } else {
        p.fade = frames;
    }
}

#[cfg(test)]
mod tests {
    use wolf_data::{Database, DbField, DbRow, DbType, DbValue};

    use super::*;
    use crate::host::Host;
    use crate::interp::Vm;
    use crate::interp::tests::{CTX, c, cs, run_all};
    use crate::vars::tests::db;
    use crate::vars::{Dbs, Vars};

    #[derive(Default)]
    struct Rec {
        sounds: Vec<SoundCmd>,
    }
    impl Host for Rec {
        fn sound(&mut self, cmd: SoundCmd) {
            self.sounds.push(cmd);
        }
        fn sound_position(&self, channel: Channel) -> i32 {
            if channel == Channel::Bgm { 1234 } else { 0 }
        }
    }

    fn table(fields: &[(&str, bool)], rows: Vec<Vec<DbValue>>) -> DbType {
        DbType {
            name: String::new(),
            description: String::new(),
            fields: fields.iter().map(|&(name, is_string)| DbField { name: name.into(), is_string }).collect(),
            rows: rows.into_iter().map(|values| DbRow { name: String::new(), values }).collect(),
        }
    }
    fn s(v: &str) -> DbValue {
        DbValue::Str(v.into())
    }
    fn i(v: i32) -> DbValue {
        DbValue::Int(v)
    }

    /// System DB with map settings (0), BGM (1), BGS (2) and SE (3) lists.
    fn sysdb() -> Database {
        let map_fields = [("file", true), ("bgm", false), ("bgs", false), ("loop", false), ("bg", false), ("bgm file", true), ("bgs file", true)];
        let list_fields = [("file", true), ("volume", false), ("frequency", false), ("loop", false)];
        let maps = table(
            &map_fields,
            vec![
                vec![s("MapData/a.mps"), i(-1), i(-1), i(0), i(0), s(""), s("")],
                vec![s("MapData/b.mps"), i(-3), i(0), i(0), i(0), s("BGM/x.ogg"), s("")],
                vec![s("MapData/c.mps"), i(0), i(-2), i(0), i(0), s(""), s("")],
            ],
        );
        let bgm = table(&list_fields, vec![vec![s("BGM/title.ogg"), i(0), i(0), i(1500)], vec![s(""), i(0), i(0), i(0)]]);
        let bgs = table(&list_fields, vec![vec![s("BGS/rain.ogg"), i(300), i(0), i(0)]]);
        let se = table(&list_fields, vec![vec![s("SE/ok.mp3"), i(70), i(120), i(0)]]);
        Database { types: vec![maps, bgm, bgs, se] }
    }
    fn vm() -> Vm {
        Vm::with_parts(Vars::with_seed(Dbs { user: db(), changeable: db(), system: sysdb() }, 1), vec![])
    }
    fn play(channel: Channel, file: &str, volume: i32, tempo: i32) -> Play {
        Play { channel, file: file.into(), volume, tempo, loop_ms: 0, start_ms: 0, fade: 0, delay: 0 }
    }

    const V0: u32 = 2_000_000;
    const V1: u32 = 2_000_001;
    const V2: u32 = 2_000_002;

    #[test]
    fn play_bgm_from_list() {
        let mut vm = vm();
        let mut host = Rec::default();
        run_all(&mut vm, vec![c(140, &[0, 30, 0, 0], 0)], &mut host);
        let want = Play { loop_ms: 1500, fade: 30, ..play(Channel::Bgm, "BGM/title.ogg", 100, 100) };
        assert_eq!(host.sounds, [SoundCmd::Play(want)]);
        assert_eq!((vm.vars.num(&CTX, 9_000_095), vm.vars.num(&CTX, 9_000_096)), (100, 100));
        assert_eq!(vm.vars.text(&CTX, 9_900_033), "BGM/title.ogg");
    }

    #[test]
    fn play_se_by_file_with_delay() {
        let mut vm = vm();
        let mut host = Rec::default();
        run_all(&mut vm, vec![cs(140, &[0x0200_0020, 5, 0, 0, 80, 110], &["SE/hit.wav"], 0)], &mut host);
        assert_eq!(host.sounds, [SoundCmd::Play(Play { delay: 5, ..play(Channel::Se, "SE/hit.wav", 80, 110) })]);
    }

    #[test]
    fn variable_source_picks_list_row_and_negative_stops() {
        let mut vm = vm();
        let mut host = Rec::default();
        let cmds = vec![
            c(121, &[V0, 0, 0, 0], 0),
            c(140, &[0x0100_0000, 0, V0, 0], 0),
            c(121, &[V0, u32::MAX, 0, 0], 0),
            c(140, &[0x0100_0000, 10, V0, 0], 0),
        ];
        run_all(&mut vm, cmds, &mut host);
        assert!(matches!(&host.sounds[0], SoundCmd::Play(p) if p.file == "BGM/title.ogg"));
        assert_eq!(host.sounds[1], SoundCmd::Stop { channel: Channel::Bgm, fade: 10 });
        assert_eq!(vm.vars.text(&CTX, 9_900_033), "");
    }

    #[test]
    fn empty_file_name_and_empty_list_row_stop() {
        let mut vm = vm();
        let mut host = Rec::default();
        let cmds = vec![cs(140, &[0x0200_0000, 10, 0, 0, 100, 100, 0], &[""], 0), c(140, &[0x0000_0100, 0, 0, 0], 0)];
        run_all(&mut vm, cmds, &mut host);
        assert_eq!(host.sounds, [SoundCmd::Stop { channel: Channel::Bgm, fade: 10 }, SoundCmd::Stop { channel: Channel::Bgm, fade: 0 }]);
    }

    #[test]
    fn stop_word_stops_with_fade() {
        let mut vm = vm();
        let mut host = Rec::default();
        run_all(&mut vm, vec![c(140, &[0xFFFF_FF00, 60, 0, 0], 0)], &mut host);
        assert_eq!(host.sounds, [SoundCmd::Stop { channel: Channel::Bgm, fade: 60 }]);
    }

    #[test]
    fn correction_scales_volume() {
        let mut vm = vm();
        let mut host = Rec::default();
        let cmds = vec![c(121, &[9_000_102, 50, 0, 0], 0), cs(140, &[0x0200_0020, 0, 0, 0, 80, 100], &["SE/hit.wav"], 0)];
        run_all(&mut vm, cmds, &mut host);
        assert!(matches!(&host.sounds[0], SoundCmd::Play(p) if p.volume == 40));
    }

    #[test]
    fn map_sounds_keep_on_minus_one_and_use_file_column_on_minus_three() {
        let mut vm = vm();
        let mut host = Rec::default();
        vm.map_sounds(0, &mut host);
        assert!(host.sounds.is_empty());
        vm.map_sounds(1, &mut host);
        assert_eq!(
            host.sounds,
            [SoundCmd::Play(play(Channel::Bgm, "BGM/x.ogg", 100, 100)), SoundCmd::Play(play(Channel::Bgs, "BGS/rain.ogg", 300, 100))]
        );
        host.sounds.clear();
        vm.map_sounds(2, &mut host);
        assert_eq!(host.sounds.len(), 1);
        vm.map_sounds(9, &mut host);
        assert_eq!(host.sounds.len(), 1);
    }

    #[test]
    fn set_variable_plus_reads_playing_bgm_and_position() {
        let mut vm = vm();
        let mut host = Rec::default();
        let cmds = vec![
            c(124, &[V0, 0x3000, 1], 0),
            c(140, &[0, 0, 0, 0], 0),
            c(124, &[V1, 0x3000, 1], 0),
            c(124, &[V2, 0x3000, 3], 0),
        ];
        run_all(&mut vm, cmds, &mut host);
        assert_eq!((vm.vars.num(&CTX, V0), vm.vars.num(&CTX, V1), vm.vars.num(&CTX, V2)), (-1, 0, 1234));
    }

    #[test]
    fn list_se_resolves_rows() {
        let mut vm = vm();
        assert_eq!(vm.list_se(0), Some(SoundCmd::Play(play(Channel::Se, "SE/ok.mp3", 70, 120))));
        assert_eq!(vm.list_se(5), None);
        assert_eq!(vm.list_se(-1), None);
    }
}
