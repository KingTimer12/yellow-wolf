# yellow-wolf — Player genérico de WolfRPG para Android (com desktop para testes)

Data: 2026-12-19

## Intenção

Criar um **player genérico** de jogos feitos no Wolf RPG Editor (incluindo a
edição Pro), escrito em Rust, cujo alvo principal é **Android**. Não é um
emulador de Windows: é uma reimplementação do motor que lê os dados do jogo
(`Data/*.wolf`, `Game.ini`, `Save/`) e executa os eventos — no estilo do
EasyRPG Player para RPG Maker.

Como esta máquina não tem Android Studio/SDK, todo o desenvolvimento e teste
acontece no **desktop (Windows)**, com o runtime simulando a experiência
Android (tela de jogo + gamepad virtual na tela, clicável com mouse).

Jogo de referência para testes: *Monster Girls Dice Board 1.3* (WolfRPG Pro,
`GamePro.exe`, arquivos DXArchive v8). Escaneado com Windows Defender: sem
ameaças. Nenhum conteúdo de jogo é versionado ou distribuído pelo projeto
(`*.zip` já está no `.gitignore`; jogos instalados ficam fora do repo).

## Objetivos

- Ler e descriptografar arquivos `.wolf` (DXArchive v8, chaves Wolf/Wolf Pro).
- Parsear os formatos do Wolf: `Game.dat`, `BasicData` (DataBase/CDataBase/
  SysDatabase `.project` + `.dat`), `CommonEvent.dat`, `TileSetData.dat`,
  mapas `.mps`, saves `.sav`.
- Interpretar os comandos de evento (mensagem, escolhas, variáveis, condições,
  loop, movimento, pictures, som, transferência, DB read/write, eventos
  comuns, etc.).
- Renderizar mapa (tiles + autotiles), personagens, pictures, janelas de
  mensagem e efeitos básicos (fade, cor de tela).
- Áudio: BGM/BGS/SE em OGG/WAV/MP3, MIDI via soundfont.
- Launcher em GPUI Kit para **instalar** jogos (importar zip ou pasta),
  listar a biblioteca e iniciar um jogo.
- Gamepad virtual na tela (D-pad + botões Confirmar/Cancelar/Menu/Shift),
  sempre visível no desktop para simular Android; teclado também funciona.
- Arquitetura em camadas com núcleo puro e testável sem janela.

## Não-objetivos (por agora)

- Build/empacotamento Android real nesta fase (não há SDK aqui). O código
  deve compilar para `aarch64-linux-android` conceitualmente, mas o APK é
  uma etapa posterior.
- Editor de jogos, tradução automática, mods.
- Compatibilidade com versões antigas de Wolf RPG (v1.x) antes da v2/v3 —
  serão tratadas quando surgir um jogo de teste.
- Plugins DLL do Windows (ex.: `GuruguruSMF4.dll` é reprodutor MIDI;
  substituído pelo nosso MIDI).

## Anti-objetivos

- Acoplar o motor ao GPUI ou ao winit: o núcleo não pode depender de UI.
- Embutir conteúdo de jogos ou chaves de jogos específicos no repositório.
- Um "funciona com este jogo" à base de hacks específicos de título.

## Restrições

- Rust edition 2024, toolchain nightly instalado (1.102). Windows 11.
- GPUI Kit (`gpui-kit = "1.0.0"`) só no launcher. O suporte mobile do GPUI
  Kit é experimental (fork `gpui-pre-mobile`, versão de GPUI desalinhada);
  portanto o launcher Android é risco isolado e pode, no pior caso, virar uma
  Activity mais simples sem mudar o resto.
- Runtime de jogo: **winit + wgpu (via `pixels`) + cpal** — escolha do usuário.
- Formatos do Wolf não têm documentação oficial; a referência são projetos
  de engenharia reversa abertos (ex.: WolfTL, UberWolf/WolfDec, wolfrpg-map-
  parser). Implementação própria, sem copiar código com licença incompatível.

## Abordagens consideradas

1. **GPUI renderizando o jogo** (buffer exibido num elemento GPUI ou sprites
   como elementos) — descartada: o usuário definiu GPUI apenas como launcher,
   e GPUI não é motor de jogo.
2. **Runtime com SDL2** — robusto no Android, mas exige C/NDK e glue Java.
3. **Runtime com macroquad** — simples, mas áudio/ciclo de vida limitados.
4. **Runtime com winit + wgpu (`pixels`) + cpal** — **escolhida**. Rust puro,
   winit tem `android-activity`, cpal usa Oboe/AAudio no Android, `pixels`
   escala o framebuffer RGBA para a superfície.

## Arquitetura

Workspace Cargo com crates em camadas (dependências só apontam para baixo):

```
yellow-wolf/
  Cargo.toml                (workspace)
  crates/
    wolf-archive/   DXArchive v8: header, tabela de arquivos, XOR por chave,
                    descompressão LZ do DxLib, derivação de chave Wolf/Pro.
                    API: Archive::open(reader) -> lista; read(path) -> bytes.
    wolf-data/      Parsers binários dos formatos Wolf (Game.dat, DB
                    project/dat, CommonEvent.dat, TileSetData.dat, .mps,
                    .sav). Tipos de domínio imutáveis. Sem I/O de arquivo:
                    recebe bytes.
    wolf-vfs/       Acesso aos arquivos do jogo instalado (já extraídos):
                    resolve caminhos do Wolf ("Data\MapChip\x.png") de forma
                    case-insensitive sobre o diretório do jogo. Cache.
    wolf-tool/      CLI de diagnóstico: extract, info, dump de mapa/DB.
    wolf-vm/        Interpretador de eventos: variáveis (normais, de
                    sistema, self-vars, strings), cálculo de "variáveis
                    especiais" (códigos 1xxxxxxx etc.), pilha de chamadas
                    de eventos comuns, threads paralelas, espera/yield.
                    Sem renderização: emite efeitos via trait.
    wolf-runtime/   Estado do jogo e loop de frame: mapa atual, eventos do
                    mapa, jogador, câmera, pictures, mensagens, escolhas,
                    transições. Renderizador por software → `Frame` RGBA na
                    resolução do jogo. Áudio como comandos para uma trait
                    `AudioSink`. Input como estado abstrato (`Buttons`).
    wolf-audio/     Implementação de áudio: decodificação (OGG/WAV/MP3 via
                    `symphonia`, MIDI via `rustysynth` + soundfont) e mixer
                    sobre `cpal`.
    wolf-host/      Binário/lib do runtime: winit + `pixels` + cpal.
                    Loop 60 FPS fixos, mapeia teclado e toque para
                    `Buttons`, desenha o overlay do gamepad virtual,
                    letterbox/escala inteira. Entrada: `wolf-host <pasta do
                    jogo>`. Em Android: `android_main` via android-activity.
    wolf-launcher/  App GPUI Kit: biblioteca de jogos, instalar (zip ou
                    pasta → diretório de biblioteca), metadados (título do
                    Game.dat, ícone), iniciar jogo (desktop: spawn do
                    processo `wolf-host`; Android: intent para a Activity
                    do jogo), remover.
```

Fluxo de dados por frame:

```
Buttons (host) → Runtime::update(buttons)
                   ├─ VM executa eventos (até yield)
                   ├─ atualiza movimentos/pictures/mensagens
                   └─ AudioSink::play_bgm/se(...)
Runtime::render(&mut Frame)  → host envia Frame ao pixels → tela
host desenha overlay do gamepad por cima (no próprio framebuffer
de saída, fora da área do jogo ou semitransparente sobre ela)
```

### Decisões do usuário

- **Descriptografia na instalação (opção A).** O launcher, ao instalar,
  descobre a chave (chaves padrão do Wolf/DxLib + detecção automática da
  chave Pro a partir do executável do jogo, no estilo UberWolf), extrai todos
  os `.wolf` e grava os arquivos soltos em `<biblioteca>/<id>/Data/`. Se a
  detecção falhar, o launcher pede a chave ao usuário. O runtime **só lê
  arquivos soltos** — `wolf-archive` é dependência do launcher e de uma CLI
  de diagnóstico, não do runtime. Custo aceito: mais espaço em disco.
  Consequência: `wolf-vfs` vira uma camada simples sobre diretório (com
  busca case-insensitive e normalização de `\`/`/`), não sobre arquivos.

### Decisões de projeto (feitas pelo builder, corrigíveis)

- **Versões**: alvo inicial Wolf v3.x/Pro (jogo de referência). Parsers
  recebem a versão detectada e ramificam onde necessário; v2.x entra quando
  houver jogo de teste. Texto: detectar Shift-JIS vs UTF-8 por versão
  (`encoding_rs`).
- **Mouse/toque no jogo**: o modelo de input tem `Buttons` **e** `Pointer`
  (posição em coordenadas do jogo + botões). Toque/clique na área do jogo vira
  mouse do Wolf; toque no overlay vira botão. O gamepad virtual fica nas
  laterais (paisagem), sem cobrir a área de jogo.
- **Escopo do plano**: marcos 1–4 planejados em detalhe (até a tela de título
  do jogo de referência); 5–8 esboçados e replanejados depois. Fidelidade:
  "jogável", não pixel/timing-perfeito; testes de golden image contra nosso
  próprio output, não contra o Windows.
- **Android**: meta é um APK com duas Activities (launcher, jogo). Se a
  versão do GPUI mobile não alinhar com `gpui-kit 1.0.0`, o launcher sai para
  um workspace separado; núcleo e host não mudam. Jogos ficam no
  armazenamento interno do app, acessível às duas Activities.
- **Saves**: meta é formato compatível com `.sav` do Wolf (importar saves do
  Windows); fica no marco 7. Até lá, o estado do runtime deve ser modelado
  com os mesmos conceitos do Wolf (variáveis, self-vars, pictures, eventos)
  para não fechar essa porta.

- **Renderização por software** no runtime (CPU, RGBA8). Resoluções do Wolf
  (320×240, 640×480, 800×600, etc.) cabem com folga a 60 FPS. GPU só para
  escalar/apresentar. Mantém o núcleo testável (golden images em testes).
- **Lógica de jogo a 60 ticks fixos**, independente do refresh do monitor.
- **Gamepad virtual**: renderizado pelo host, não pelo runtime. No desktop
  fica sempre visível (modo "simular Android"), com layout paisagem: D-pad à
  esquerda, botões à direita, jogo centralizado. Flag `--no-touch-overlay`
  para esconder.
- **Input**: mouse/toque sobre o overlay e teclado (setas, Z/Enter =
  confirmar, X/Esc = cancelar, Shift) mapeiam para o mesmo `Buttons`.
- **Biblioteca de jogos (desktop)**: `%APPDATA%/yellow-wolf/games/<id>/`.
  Instalar = extrair zip/copiar pasta; detectar raiz pelo `Data/` ou
  `Data.wolf`.
- **Erros**: `thiserror` nos crates de biblioteca, `anyhow` nos binários.
  Comando de evento não implementado → log de aviso + segue (não trava).
- **Logs**: `log` + `env_logger` (desktop) / `android_logger` (Android).
- **Fonte**: renderização de texto via `fontdue`, usando a fonte do jogo
  (TTF na pasta do jogo) ou uma fonte japonesa padrão configurável (Wolf usa
  MS Gothic por padrão; jogos japoneses exigem cobertura CJK).
- **Testes**: unitários com fixtures sintéticas por crate; testes de
  integração contra o jogo de referência ativados por variável de ambiente
  (`WOLF_TEST_GAME=<pasta>`), nunca versionando dados do jogo.

## Marcos

1. **Fundação**: workspace, `wolf-archive` lendo/descriptografando os
   `.wolf` do jogo de referência, CLI `wolf-tool extract <jogo> <destino>`
   (mesma rotina que o launcher usará na instalação), `wolf-vfs` sobre
   diretório.
2. **Dados**: parsers de `Game.dat`, DBs, `CommonEvent.dat`, `TileSetData`,
   `.mps`. CLI que imprime resumo do jogo.
3. **Host + mapa**: `wolf-host` abre janela, overlay do gamepad, renderiza o
   primeiro mapa com tiles/autotiles e herói andando.
4. **VM básica**: mensagens, escolhas, variáveis, condições, eventos comuns,
   pictures, transferência. Meta: tela de título do jogo de referência.
5. **Áudio**: BGM/SE (OGG/WAV/MIDI).
6. **Launcher GPUI**: instalar/listar/iniciar jogos.
7. **Cobertura**: ampliar comandos até o jogo de referência ser jogável;
   saves.
8. **Android**: empacotamento (`cargo-apk`/xbuild), Activity do jogo,
   launcher GPUI mobile (experimental).

## Riscos

- **Criptografia Wolf Pro**: chaves por jogo/derivadas; pode exigir
  engenharia reversa adicional. Mitigação: marco 1 valida isso primeiro;
  fallback de chave digitada pelo usuário.
- **Distribuição**: o app **não** vai para a Play Store (decisão do
  usuário); distribuição por APK direto. Sem restrição de política de loja.
- **Volume de comandos de evento**: centenas; cobertura incremental guiada
  pelo jogo de referência e logs de "comando não implementado".
- **GPUI no Android**: experimental; launcher Android pode precisar de
  fallback.
- **Comportamento sem especificação**: diferenças sutis de timing/
  renderização; comparar com o jogo rodando no Windows.

## Deixado para o builder

- Estrutura interna de cada crate, nomes de tipos, ordem exata dos comandos
  implementados dentro de cada marco.
- Escolha de crates auxiliares menores (ex.: `zip`, `image`/`png`,
  `encoding_rs` para Shift-JIS/UTF-8).
