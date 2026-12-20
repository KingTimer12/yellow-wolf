# Plano 1 — Fundação (workspace, wolf-archive, wolf-tool, wolf-vfs) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Workspace Cargo com todos os crates da arquitetura, e um `wolf-archive` capaz de extrair os `.wolf` (DXA v8, Wolf v3.x) do jogo de referência para arquivos soltos, exposto pela CLI `wolf-tool extract`, mais o `wolf-vfs` que lê o jogo instalado.

**Architecture:** Núcleo puro em crates de biblioteca sem UI. `wolf-archive` recebe bytes e devolve entradas/arquivos; `extract_game` (mesma rotina que o launcher usará) grava em diretório. `wolf-vfs` resolve caminhos estilo Wolf (case-insensitive, `\` ou `/`) sobre o diretório extraído. Crates futuros existem como esqueleto documentado.

**Tech Stack:** Rust 2024 (nightly 1.102 instalado), `thiserror`, `anyhow`, `clap` (derive), `crc32fast`, `encoding_rs`, `sha2`, `log`/`env_logger`, `tempfile` (dev).

**Spec:** `docs/superpowers/specs/2026-12-19-wolf-player-design.md`

**Referência de algoritmo (MIT, Copyright (c) 2023 Sinflower):** `github.com/Sinflower/UberWolf` commit `f4191375d289171b1f29dbc5ca320133b2b4b96a`. Clonar em `C:\Users\FF15\AppData\Local\Temp\claude\s\670520174094\scratchpad\research\UberWolf` (já clonado; se sumir, `git clone` + `git checkout` do commit). Arquivos usados: `3rdParty/DXLib/DXArchive.cpp`, `3rdParty/DXLib/Huffman.cpp`, `UberWolfLib/WolfDec.cpp`, `UberWolfLib/WolfCrypt/{WolfCrypt,WolfAes,WolfRng,WolfDataDecrypt,WolfSha512,WolfCryptUtils}.hpp`, `UberWolfLib/WolfRPG/FileCoder.hpp`. Porte fiel (mesma aritmética), estilo Rust idiomático; **sem estado global** (ex.: `msvc_rand` vira struct).

## Global Constraints

- Núcleo (`wolf-archive`, `wolf-vfs`, `wolf-data`, `wolf-vm`, `wolf-runtime`) não depende de UI/winit/GPUI.
- Nenhum conteúdo de jogo nem arquivo extraído versionado. Testes com jogo real só rodam se `WOLF_TEST_GAME` apontar para a pasta do jogo (a que contém `Data/`); senão o teste retorna cedo (`eprintln!` + `return`).
- Erros: `thiserror` em bibliotecas, `anyhow` em binários. Nenhum `unwrap()`/`panic!` em caminho de dados não confiáveis: todo acesso por offset do arquivo usa bounds-check e vira `ArchiveError::Corrupt`.
- Sem `pub` fields em tipos de API; construtores + métodos leitores.
- Arquivos portados do UberWolf levam cabeçalho `// Ported from UberWolf (MIT, Copyright (c) 2023 Sinflower), <arquivo de origem>`; `THIRD_PARTY_NOTICES.md` na raiz com a licença MIT completa.
- Escopo de criptografia deste plano: DXA v8 com chave string (cv 0), Wolf v3.00 (0x12C), v3.14 (0x13A), v3.31 (0x14B), v3.50 (0x15E), e chave fornecida pelo usuário. **Fora deste plano:** DXA v5/v6 (Wolf 2.0x/2.1x/2.20), ChaCha (0x64/0xC8), derivação de chave Pro (cv ≥ 1000), `.wolfx`. Essas cv retornam `ArchiveError::UnsupportedCrypt { crypt_version }`.

## Review Focus

1. **Arquivo `.wolf` pequeno (< 0x440 bytes)** — UberWolf pula por bug; aqui deve extrair normalmente (AES-CTR cobre `min(0x400, size-64)`). Teste na Task 6.
2. **Nomes em Shift-JIS com japonês e caminhos maliciosos** (`..`, `C:`, `\`, NUL) — devem virar caminho UTF-8 seguro dentro do destino; componente proibido → erro, nunca escrever fora de `dest`. Teste na Task 7.
3. **Flag `NO_HEAD_PRESS`** — tabelas lidas a partir de `FileNameTableStartAddress` (UberWolf esquece o seek). Teste na Task 4.
4. **Dados corrompidos/truncados** (offsets além do fim, LZ com distância inválida) — `Err(Corrupt)`, nunca panic. Testes nas Tasks 3 e 4.
5. **Extração interrompida** — extrair em `<dest>.partial` e renomear no fim; reextrair sobre destino existente substitui por completo. Teste na Task 7.

---

## File Structure

```
Cargo.toml                      workspace (members = crates/*), [workspace.dependencies]
THIRD_PARTY_NOTICES.md
crates/
  wolf-archive/src/
    lib.rs          reexports: Archive, Entry, KeySpec, ArchiveError, extract_game, ExtractReport
    error.rs        ArchiveError
    rng.rs          MsvcRand, Mt19937, xorshift32 (struct, sem static)
    key.rs          DX key: key_create, key_conv, DEFAULT_KEY_STRING
    lz.rs           lz_decode
    huffman.rs      huffman_decode
    cipher.rs       Cipher (None | Dx | Wolf) + apply
    wolf/mod.rs     KnownKey, KNOWN_KEYS, crypt_version(), is_new_crypt(), is_v35()
    wolf/crypt.rs   crypt_addresses, WolfTable (initWolfCrypt + xor)
    wolf/aes.rs     WolfAes (key expansion modificada) + ctr
    dxa/mod.rs      Archive::open, entries, read
    dxa/header.rs   Header (64 bytes)
    dxa/tables.rs   FileHead, Directory, nomes, walk da árvore
    inner/mod.rs    decrypt_inner_file(name, bytes) -> bytes (prefixo anti-unpack + .dat/.project)
    inner/v31.rs  inner/v33.rs  inner/v35.rs
    extract.rs      extract_game
  wolf-archive/tests/real_game.rs   (WOLF_TEST_GAME)
  wolf-vfs/src/lib.rs               GameFs
  wolf-tool/src/main.rs             CLI extract/info/list
  wolf-data/ wolf-vm/ wolf-runtime/ wolf-audio/ wolf-host/ wolf-launcher/   esqueletos
```

---

### Task 1: Workspace e esqueletos

**Files:**
- Modify: `Cargo.toml` (vira workspace; remover `[package]`)
- Delete: `src/main.rs`
- Create: `crates/<cada crate>/Cargo.toml` + `src/lib.rs` (ou `src/main.rs` para `wolf-host`, `wolf-launcher`, `wolf-tool`), `THIRD_PARTY_NOTICES.md`, `README.md`
- Modify: `.gitignore` (adicionar `*.partial/`)

**Interfaces:**
- Produces: crates `wolf-archive`, `wolf-vfs`, `wolf-data`, `wolf-vm`, `wolf-runtime`, `wolf-audio` (lib), `wolf-host`, `wolf-launcher`, `wolf-tool` (bin). `edition = "2024"`, `version = "0.1.0"`, `license = "MIT"` via `[workspace.package]`.

- [ ] **Step 1:** Escrever workspace: `resolver = "3"`, `members = ["crates/*"]`, `[workspace.dependencies]` com `thiserror = "2"`, `anyhow = "1"`, `clap = { version = "4", features = ["derive"] }`, `crc32fast = "1"`, `encoding_rs = "0.8"`, `sha2 = "0.10"`, `log = "0.4"`, `env_logger = "0.11"`, `tempfile = "3"`. `[workspace.lints.rust] unsafe_code = "forbid"`; `[workspace.lints.clippy] unwrap_used = "warn"`.
- [ ] **Step 2:** Cada crate: `lib.rs` com doc de módulo (`//!`) descrevendo a responsabilidade (copiar da seção Arquitetura do spec). Binários `wolf-host`/`wolf-launcher`: `main` que imprime `"<nome>: not implemented yet"`. `README.md`: visão do projeto em 1 parágrafo + tabela de crates + como rodar testes com `WOLF_TEST_GAME`.
- [ ] **Step 3:** `THIRD_PARTY_NOTICES.md` com o texto MIT do `LICENSE` do UberWolf.
- [ ] **Step 4:** Run `cargo build --workspace && cargo test --workspace` → Expected: compila, 0 testes falhando.
- [ ] **Step 5:** Commit `chore: set up cargo workspace with engine crates`.

---

### Task 2: Primitivas — RNGs e chave DX

**Files:**
- Create: `crates/wolf-archive/src/{error.rs,rng.rs,key.rs}`

**Interfaces:**
- Produces:
  - `pub(crate) struct MsvcRand { state: u32 }` — `new(seed: u32)`, `next(&mut self) -> u32` (`s = s*214013 + 2531011; (s >> 16) & 0x7FFF`, wrapping).
  - `pub(crate) struct Mt19937` — `new(seed: u32)`, `next_u32(&mut self) -> u32` (MT19937 padrão).
  - `pub(crate) struct XorShift32 { state: u32 }` — portar semântica de `xorshift32` de `WolfCrypt.hpp:104` (lá usa `static`; aqui estado explícito; `seed != 0` reseta).
  - `pub(crate) const DEFAULT_KEY_STRING: &[u8] = b"DXBDXARC";`
  - `pub(crate) fn key_create(src: &[u8]) -> [u8; 7]` — src com len < 4 é substituído por `DEFAULT_KEY_STRING`; CRC32 dos bytes pares → key[0..4] LE; CRC32 dos ímpares → 3 bytes baixos LE em key[4..7].
  - `pub(crate) fn key_conv(data: &mut [u8], pos: u64, key: &[u8; 7])` — `data[i] ^= key[(pos + i) % 7]`.
  - `pub enum ArchiveError { Io(std::io::Error), NotDxa, UnsupportedVersion(u16), UnsupportedCrypt { crypt_version: u16 }, WrongKey, Corrupt(&'static str), UnsafePath(String) }` com `#[derive(thiserror::Error, Debug)]`.

- [ ] **Step 1: Testes que falham** (em `rng.rs`/`key.rs`, `#[cfg(test)]`):

```rust
#[test] fn msvc_rand_matches_crt() {
    let mut r = MsvcRand::new(1);
    assert_eq!([r.next(), r.next(), r.next()], [41, 18467, 6334]);
}
#[test] fn mt19937_reference() {
    let mut m = Mt19937::new(5489);
    assert_eq!(m.next_u32(), 3499211612);
}
#[test] fn key_conv_is_involution_and_positional() {
    let key = key_create(b"abcdefgh");
    let mut d = *b"hello world";
    key_conv(&mut d, 3, &key);
    assert_ne!(&d, b"hello world");
    key_conv(&mut d, 3, &key);
    assert_eq!(&d, b"hello world");
}
#[test] fn key_create_short_uses_default() {
    assert_eq!(key_create(b"ab"), key_create(DEFAULT_KEY_STRING));
}
```

- [ ] **Step 2:** Run `cargo test -p wolf-archive` → FAIL (não compila).
- [ ] **Step 3:** Implementar (crc32 via `crc32fast::Hasher`).
- [ ] **Step 4:** Run `cargo test -p wolf-archive` → PASS.
- [ ] **Step 5:** Commit `feat(archive): add rng and dx key primitives`.

---

### Task 3: Descompressão LZ e Huffman do DxLib

**Files:**
- Create: `crates/wolf-archive/src/{lz.rs,huffman.rs}`

**Interfaces:**
- Produces:
  - `pub(crate) fn lz_decode(src: &[u8]) -> Result<Vec<u8>, ArchiveError>` — header `u32 dest_size, u32 src_size (inclui 9 bytes), u8 keycode`; formato exato em `DXArchive.cpp` (`DXArchive::Decode`). Distância/comprimento fora do buffer → `Corrupt("lz")`.
  - `pub(crate) fn huffman_decode(src: &[u8]) -> Result<Vec<u8>, ArchiveError>` — porte de `Huffman.cpp` (`Huffman_Decode`): header MSB-first, 256 pesos delta com sinal (u16 wrapping), árvore com desempate "estrito >", raiz 510, payload LSB-first. Pode ignorar a tabela de lookup de 9 bits.

- [ ] **Step 1: Testes que falham** (stream LZ montado à mão):

```rust
#[test] fn lz_literals_and_escape() {
    // keycode 0xAA; "AB", keycode escapado, "C"
    let body = [b'A', b'B', 0xAA, 0xAA, b'C'];
    let mut src = Vec::new();
    src.extend_from_slice(&4u32.to_le_bytes());
    src.extend_from_slice(&((9 + body.len()) as u32).to_le_bytes());
    src.push(0xAA);
    src.extend_from_slice(&body);
    assert_eq!(lz_decode(&src).unwrap(), vec![b'A', b'B', 0xAA, b'C']);
}
#[test] fn lz_back_reference_overlapping() {
    // "AB" + match len 4 (code=0 → len=0+4), dist u8 value 1 → dist 2  => "ABABAB"
    let body = [b'A', b'B', 0xAA, 0x00, 0x01];
    // montar header como acima com dest_size = 6
    // assert_eq!(..., b"ABABAB")
}
#[test] fn lz_bad_distance_is_error() { /* dist > produzido → Err(Corrupt) */ }
#[test] fn huffman_truncated_is_error() {
    assert!(huffman_decode(&[0xFF]).is_err());
}
```

Huffman não tem vetor sintético simples: sua validação de sucesso é o teste de integração da Task 6 (arquivos do jogo real usam Huffman nas tabelas).

- [ ] **Step 2:** Run `cargo test -p wolf-archive lz huffman` → FAIL.
- [ ] **Step 3:** Implementar ambos.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(archive): add dxlib lz and huffman decoders`.

---

### Task 4: Leitor DXA v8 (cifra DX padrão / sem chave)

**Files:**
- Create: `crates/wolf-archive/src/{cipher.rs,dxa/mod.rs,dxa/header.rs,dxa/tables.rs}`; `crates/wolf-archive/src/dxa/test_builder.rs` (`#[cfg(test)]`)

**Interfaces:**
- Consumes: Task 2 (`key_create`, `key_conv`), Task 3.
- Produces:
  - `pub(crate) enum Cipher { None, Dx { key_string: Vec<u8> }, Wolf(Box<crate::wolf::crypt::WolfTable>) }` com `fn apply(&self, data: &mut [u8], pos: u64, file_key: Option<&[u8; 7]>)` — `None`: nada; `Dx`: `key_conv` com `file_key.unwrap_or(global)`; `Wolf`: `WolfTable::xor` (ignora `file_key`).
  - `pub(crate) struct Header` (layout 64 bytes do spec da pesquisa: `head, version, head_size, data_start, name_table_start, file_table_start, dir_table_start, char_code, flags, huffman_kb, reserve: [u8;15]`) + `fn parse(b: &[u8; 64]) -> Result<Header, ArchiveError>`; `crypt_version() = (flags >> 16) as u16`.
  - `pub struct Entry` — leitores: `path(&self) -> &str` (separador `/`, nome original decodificado de Shift-JIS via `encoding_rs::SHIFT_JIS`, ou UTF-8 se `char_code == 65001`), `size(&self) -> u64`. Campos internos: offsets, `press_size`, `huff_size`, `file_key: [u8;7]`.
  - `pub struct Archive` — `pub fn open(bytes: Vec<u8>, key: &KeySpec) -> Result<Archive, ArchiveError>`, `pub fn entries(&self) -> &[Entry]` (só arquivos, sem diretórios, ordem da árvore), `pub fn read(&self, entry: &Entry) -> Result<Vec<u8>, ArchiveError>`, `pub fn crypt_version(&self) -> u16`.
  - `pub enum KeySpec { Auto, KeyString(Vec<u8>) }` — neste task, `Auto` com cv 0 tenta: sem chave se flag `NO_KEY`, senão cada chave cv 0 de `KNOWN_KEYS` (Task 5; até lá, só `DEFAULT_KEY_STRING`), aceitando a primeira cujo diretório raiz decodifica com nomes válidos; nenhuma → `WrongKey`.
- Regras (de `DXArchive.cpp`): tabelas em `bytes[name_table_start..]` decifradas na posição 0; se `NO_HEAD_PRESS` (0x2) não setado → Huffman → LZ → `head_size` bytes, senão ler `head_size` bytes a partir de `name_table_start` (não do início). Chave por arquivo = `key_create(key_string ++ nome_maiúsculo ++ nomes_maiúsculos dos diretórios ancestrais até antes da raiz)`. Leitura de dados: posição de cifra `= DataSize` (e `DataSize + HuffPressDataSize` para o miolo cru do Huffman parcial); montagem LZ+Huffman / só Huffman / só LZ / cru, incluindo regra `HuffmanEncodeKB` head/tail.
- `test_builder.rs`: `fn build_archive(files: &[(&str, &[u8])], flags: u32, key: Option<&[u8]>) -> Vec<u8>` — escreve DXA v8 **sem compressão** (`press = huff = u64::MAX`, flags inclui `NO_HEAD_PRESS`), um nível de subdiretório suportado, nomes ASCII ou Shift-JIS já codificados, cifra DX opcional.

- [ ] **Step 1: Testes que falham:**

```rust
#[test] fn reads_plain_archive_with_subdir() {
    let a = build_archive(&[("Game.dat", b"GAME"), ("Map/A.mps", b"MAPA")], 0x1 | 0x2, None);
    let ar = Archive::open(a, &KeySpec::Auto).unwrap();
    let paths: Vec<_> = ar.entries().iter().map(|e| e.path().to_owned()).collect();
    assert_eq!(paths, ["Game.dat", "Map/A.mps"]);
    assert_eq!(ar.read(&ar.entries()[1]).unwrap(), b"MAPA");
}
#[test] fn reads_dx_keyed_archive() {
    let a = build_archive(&[("x.txt", b"secret")], 0x2, Some(b"mykey123"));
    let ar = Archive::open(a, &KeySpec::KeyString(b"mykey123".to_vec())).unwrap();
    assert_eq!(ar.read(&ar.entries()[0]).unwrap(), b"secret");
}
#[test] fn wrong_key_is_error() {
    let a = build_archive(&[("x.txt", b"secret")], 0x2, Some(b"mykey123"));
    assert!(matches!(Archive::open(a, &KeySpec::KeyString(b"other!!!".to_vec())), Err(ArchiveError::WrongKey)));
}
#[test] fn truncated_archive_is_corrupt_not_panic() {
    let mut a = build_archive(&[("x.txt", b"secret")], 0x3, None);
    a.truncate(a.len() - 10);
    assert!(Archive::open(a, &KeySpec::Auto).is_err());
}
#[test] fn not_dxa() { assert!(matches!(Archive::open(b"PK\x03\x04".to_vec(), &KeySpec::Auto), Err(ArchiveError::NotDxa))); }
```

- [ ] **Step 2:** Run `cargo test -p wolf-archive dxa` → FAIL.
- [ ] **Step 3:** Implementar `Header`, tabelas, walk, `Archive`, `Cipher::{None,Dx}`.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(archive): read dxa v8 archives`.

---

### Task 5: Criptografia Wolf v3.x (new crypt) e tabela de chaves

**Files:**
- Create: `crates/wolf-archive/src/wolf/{mod.rs,crypt.rs,aes.rs}`
- Modify: `crates/wolf-archive/src/dxa/mod.rs` (caminho `Auto` por cv), `cipher.rs`

**Interfaces:**
- Consumes: Task 2 (`MsvcRand`, `XorShift32`), Task 4 (`Header`, `Cipher`).
- Produces:
  - `pub(crate) struct KnownKey { name: &'static str, crypt_version: u16, key_string: &'static [u8] }` e `pub(crate) const KNOWN_KEYS: &[KnownKey]` — copiar de `WolfDec.cpp` exatamente as entradas DXA v8: "Wolf RPG v2.225" (cv 0), "Wolf RPG v3.00" (0x12C), "Wolf RPG v3.14" (0x13A), "Wolf RPG v3.31" (0x14B), "Wolf RPG v3.50" (0x15E), "One Way Heroics" (0), "One Way Heroics Plus" (0). `key_string` = bytes até o primeiro 0x00.
  - `pub(crate) fn is_new_crypt(cv: u16) -> bool { (331..1000).contains(&cv) || cv >= 1010 }`, `pub(crate) fn is_v35(cv: u16) -> bool { (0x15E..0x3E8).contains(&cv) || cv >= 0x3FC }`.
  - `pub(crate) fn crypt_addresses(header_bytes: &mut [u8; 64], cv: u16)` — porte de `cryptAddresses` (`WolfCrypt.hpp:269`), lê `pwd = header_bytes[49..64]`.
  - `pub(crate) struct WolfTable { table: [u8; 768], cv: u16 }` — `fn new(cv: u16, pwd: &[u8; 15], key_string: &[u8], other: bool, key2: Option<&[u8; 4]>) -> Self` (porte de `initWolfCrypt`, `WolfCrypt.hpp:117`, incluindo `calcSalt` e o switch de reescrita **verbatim**); `fn xor(&self, data: &mut [u8], pos: u64)` (porte de `wolfCrypt`, `WolfCrypt.hpp:44`, variantes v3.5 e não-v3.5).
  - `pub(crate) struct WolfAes` — `fn new(pwd: &[u8; 15], cv: u16, pro_key: [u8; 4]) -> Self` (porte de `initAES128` + key expansion modificada de `WolfAes.hpp`), `fn ctr_apply(&mut self, data: &mut [u8])` (CTR, contador 128-bit big-endian, estado contínuo entre chamadas).
  - Fluxo em `Archive::open` quando `is_new_crypt(cv)` (porte de `DecodeArchive` em `DXArchive.cpp`): (1) `crypt_addresses` no header; (2) sobrescrever `bytes[0..64]`; (3) `WolfTable::new(other=true)` e `xor` em `bytes[64..len-64]` com posição inicial 64; (4) `WolfAes`: `ctr_apply(bytes[64 .. 64+min(body_size, len-64)])` com `body_size = 0x400` (v3.5: derivado conforme `DecodeArchive`), depois continuar o mesmo estado em `bytes[name_table_start..]`; **não** pular arquivos pequenos; (5) `Cipher::Wolf(WolfTable::new(other=false, key2=None))` para tabelas e dados. Para cv ∈ {0x12C, 0x13A} (não-new-crypt), seguir o caminho que `DecodeArchive` usa para essas versões (verificar no fonte; esperado: DX padrão com a chave da tabela).
  - cv desconhecida ou Pro/ChaCha → `UnsupportedCrypt { crypt_version }`.

- [ ] **Step 1: Testes que falham:**

```rust
#[test] fn version_predicates() {
    assert!(is_new_crypt(0x14B) && !is_new_crypt(0x13A) && !is_v35(0x14B) && is_v35(0x15E));
}
#[test] fn known_keys_cover_v331() {
    let k = KNOWN_KEYS.iter().find(|k| k.crypt_version == 0x14B).unwrap();
    assert_eq!(&k.key_string[..4], &[0xCA, 0x08, 0x4C, 0x5D]);
    assert!(!k.key_string.contains(&0));
}
#[test] fn wolf_table_xor_is_involution() {
    let t = WolfTable::new(0x14B, &[7u8; 15], b"abc", false, None);
    let mut d = vec![1u8; 300]; t.xor(&mut d, 1000); t.xor(&mut d, 1000);
    assert_eq!(d, vec![1u8; 300]);
}
#[test] fn pro_crypt_unsupported() { /* header com flags = 1000 << 16 → Err(UnsupportedCrypt { crypt_version: 1000 }) */ }
```

A prova de correção do porte é o teste de integração da Task 6.

- [ ] **Step 2:** Run `cargo test -p wolf-archive wolf` → FAIL.
- [ ] **Step 3:** Implementar portes.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(archive): support wolf rpg v3.x archive crypto`.

---

### Task 6: Teste de integração com o jogo de referência

**Files:**
- Create: `crates/wolf-archive/tests/real_game.rs`

**Interfaces:**
- Consumes: `Archive`, `KeySpec` (Tasks 4–5).

Pré-requisito manual (uma vez, fora do repo): extrair `Monster_Girls_Dice_Board-1.3.zip` para `D:\app\games\mgdb\` e usar `WOLF_TEST_GAME=D:\app\games\mgdb\Monster Girls Dice Board`.

- [ ] **Step 1: Escrever testes:**

```rust
fn game_dir() -> Option<PathBuf> { std::env::var_os("WOLF_TEST_GAME").map(PathBuf::from) }

#[test] fn basicdata_opens_with_auto_key() {
    let Some(g) = game_dir() else { eprintln!("WOLF_TEST_GAME not set; skipping"); return; };
    let ar = Archive::open(std::fs::read(g.join("Data/BasicData.wolf")).unwrap(), &KeySpec::Auto).unwrap();
    assert_eq!(ar.crypt_version(), 0x14B);
    let names: Vec<_> = ar.entries().iter().map(|e| e.path().to_ascii_lowercase()).collect();
    for want in ["game.dat", "commonevent.dat", "database.dat", "database.project", "tilesetdata.dat"] {
        assert!(names.iter().any(|n| n.ends_with(want)), "missing {want}: {names:?}");
    }
    for e in ar.entries() { assert_eq!(ar.read(e).unwrap().len() as u64, e.size(), "{}", e.path()); }
}
#[test] fn every_archive_reads_fully() {
    // para cada Data/*.wolf: open Auto, ler todas as entradas, tamanho confere
}
#[test] fn picture_entries_are_valid_images() {
    // em Picture.wolf: primeira entrada .png começa com b"\x89PNG"
}
#[test] fn smallest_archive_reads() {
    // SystemFile.wolf ou o menor .wolf: abre e lê tudo (cobre caminho de arquivo pequeno)
}
```

- [ ] **Step 2:** Run `$env:WOLF_TEST_GAME='D:\app\games\mgdb\Monster Girls Dice Board'; cargo test -p wolf-archive --test real_game -- --nocapture` → Expected: PASS em todos. Se falhar, depurar comparando com UberWolf (superpowers:systematic-debugging); falhas de Huffman/LZ/crypto voltam às Tasks 3/5.
- [ ] **Step 3:** Run sem a variável → testes passam com mensagem de skip.
- [ ] **Step 4:** Commit `test(archive): integration tests against reference game`.

---

### Task 7: Pós-processamento de arquivos internos e `extract_game`

**Files:**
- Create: `crates/wolf-archive/src/inner/{mod.rs,v31.rs,v33.rs,v35.rs}`, `crates/wolf-archive/src/extract.rs`
- Modify: `crates/wolf-archive/tests/real_game.rs`

**Interfaces:**
- Consumes: `Archive`, `KeySpec`, `Mt19937`, `XorShift32`, `WolfAes` (se o v3.3 reaproveitar; senão o AES de `WolfDataDecrypt.hpp`).
- Produces:
  - `pub fn decrypt_inner_file(file_name: &str, bytes: Vec<u8>) -> Result<Vec<u8>, ArchiveError>` — (a) remover prefixo de 62 bytes `"Extracting data from encrypted files violates the guidelines.\0"` em `game.dat`, `cdatabase.dat`, `database.dat`, `commonevent.dat` (case-insensitive); (b) para `Game.dat`, `CommonEvent.dat`, `DataBase.dat`, `CDataBase.dat`, `SysDatabase.dat`, `TileSetData.dat` e seus `.project`: porte de `FileCoder.hpp` + `WolfDataDecrypt.hpp` (v3.1 `b[5] < 0x55`, v3.3 `0x55..=0x56`, v3.5 `>= 0x57` com SHA-512 via `sha2`); se `b[1] != 0x50` e `b[0] != 0`, XOR v2.0. Arquivo não criptografado → devolve igual. Ambiguidade conhecida (v3.1: XOR a partir do byte 0 vs. após header de 10 bytes) — decidir pelo que produz `Game.dat` legível no jogo real e registrar a decisão em comentário. A semente do `.project` vem do `.dat` correspondente: a API recebe os dois — `pub fn decrypt_inner_pair(dat: Vec<u8>, project: Option<Vec<u8>>) -> Result<(Vec<u8>, Option<Vec<u8>>), ArchiveError>`; `decrypt_inner_file` cobre os sem par.
  - `pub struct ExtractReport` — leitores `archives(&self) -> usize`, `files(&self) -> usize`, `bytes(&self) -> u64`, `crypt_versions(&self) -> &[(String, u16)]`.
  - `pub fn extract_game(game_dir: &Path, dest: &Path, key: &KeySpec, progress: &mut dyn FnMut(&str)) -> Result<ExtractReport, ArchiveError>` — copia tudo de `game_dir` exceto `Data/*.wolf`, `*.exe`, `*.dll`; cada `Data/X.wolf` vira `Data/X/<entradas>`; aplica pós-processamento em `Data/BasicData/`; escreve em `<dest>.partial` e renomeia para `dest` ao final (removendo `dest` antigo); componentes de caminho validados: rejeitar vazio, `.`, `..`, `:` , prefixo de drive, NUL → `UnsafePath`. Se `game_dir` contém `Data.wolf` (jogo empacotado num arquivo só), extrair para `Data/`.

- [ ] **Step 1: Testes que falham** (unitários em `extract.rs`, usando `test_builder` + `tempfile`):

```rust
#[test] fn extracts_into_data_subdirs() {
    // game/ com Game.ini e Data/BasicData.wolf (build_archive com "Game.dat")
    // → dest/Game.ini e dest/Data/BasicData/Game.dat existem; sem dest.partial
}
#[test] fn rejects_parent_dir_entry() {
    // build_archive com nome "../evil.txt" → Err(UnsafePath), nada fora de dest, dest não existe
}
#[test] fn re_extract_replaces_dest() {
    // dest com arquivo velho "stale.txt" → após extract, stale.txt não existe
}
#[test] fn strips_anti_unpack_prefix() {
    let mut b = b"Extracting data from encrypted files violates the guidelines.\0".to_vec();
    b.extend_from_slice(b"\0\0rest");
    assert_eq!(decrypt_inner_file("Game.dat", b).unwrap(), b"\0\0rest");
}
#[test] fn japanese_name_roundtrips() {
    // entrada Shift-JIS "画像.png" → dest/Data/X/画像.png
}
```

E em `real_game.rs`:

```rust
#[test] fn extract_reference_game() {
    // extract_game(g, tmp, Auto) → Data/BasicData/Game.dat existe; após decrypt_inner,
    // Game.dat contém o título do jogo em Shift-JIS ou UTF-8 (assert: contém b"Dice" ou
    // decodifica sem erro e report.files() > 1000)
}
```

- [ ] **Step 2:** Run `cargo test -p wolf-archive` → FAIL.
- [ ] **Step 3:** Implementar `inner` e `extract`.
- [ ] **Step 4:** Run `cargo test -p wolf-archive` (com e sem `WOLF_TEST_GAME`) → PASS.
- [ ] **Step 5:** Commit `feat(archive): extract games and decrypt inner data files`.

---

### Task 8: CLI `wolf-tool`

**Files:**
- Create: `crates/wolf-tool/src/main.rs`

**Interfaces:**
- Consumes: `extract_game`, `Archive`, `KeySpec`.
- Produces (subcomandos `clap`):
  - `wolf-tool extract <GAME_DIR> <DEST> [--key <STRING>]` — imprime progresso (`progress` callback) e resumo do `ExtractReport`. `--key` → `KeySpec::KeyString`.
  - `wolf-tool list <ARCHIVE.wolf> [--key <STRING>]` — `path\tsize` por linha + linha final `crypt_version=0x...`.
  - `wolf-tool info <GAME_DIR>` — lista `Data/*.wolf` com crypt version e nome da chave conhecida (ou `unsupported`).
  - Erros saem como `anyhow` com contexto do arquivo; código de saída 1.

- [ ] **Step 1:** Teste de CLI em `crates/wolf-tool/tests/cli.rs` com `std::process::Command` sobre `env!("CARGO_BIN_EXE_wolf-tool")`: `list` de um arquivo inexistente → status != 0 e stderr contém o caminho.
- [ ] **Step 2:** Run `cargo test -p wolf-tool` → FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Run `cargo test -p wolf-tool` → PASS; manual: `cargo run -p wolf-tool -- extract "D:\app\games\mgdb\Monster Girls Dice Board" D:\app\games\mgdb-extracted` → termina com resumo, `D:\app\games\mgdb-extracted\Data\BasicData\Game.dat` existe.
- [ ] **Step 5:** Commit `feat(tool): add wolf-tool cli`.

---

### Task 9: `wolf-vfs`

**Files:**
- Create: `crates/wolf-vfs/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub struct GameFs` — `pub fn open(root: &Path) -> Result<GameFs, VfsError>` (exige `root/Data` existir), `pub fn resolve(&self, wolf_path: &str) -> Option<PathBuf>` (aceita `\` e `/`, case-insensitive por componente, rejeita `..`/absolutos → `None`), `pub fn read(&self, wolf_path: &str) -> Result<Vec<u8>, VfsError>`, `pub fn root(&self) -> &Path`.
  - `pub enum VfsError { Io(std::io::Error), NotAGame(PathBuf), NotFound(String) }`.
  - Cache de listagem de diretório (`HashMap<PathBuf, HashMap<String /*lowercase*/, OsString>>`) atrás de `RefCell`/`Mutex` — escolha do implementador; `GameFs: Send`.

- [ ] **Step 1: Testes que falham** (`tempfile`):

```rust
#[test] fn resolves_case_insensitive_backslash() {
    // cria root/Data/MapChip/Tile.png
    let fs = GameFs::open(root).unwrap();
    assert!(fs.resolve(r"Data\mapchip\TILE.PNG").is_some());
}
#[test] fn rejects_escape() { assert!(fs.resolve(r"Data\..\..\secret").is_none()); }
#[test] fn not_a_game() { assert!(matches!(GameFs::open(empty_dir), Err(VfsError::NotAGame(_)))); }
#[test] fn read_missing_is_not_found() { assert!(matches!(fs.read("Data/nope.png"), Err(VfsError::NotFound(_)))); }
```

- [ ] **Step 2:** Run `cargo test -p wolf-vfs` → FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Run `cargo test --workspace` → PASS; `cargo clippy --workspace -- -D warnings` → limpo.
- [ ] **Step 5:** Commit `feat(vfs): add case-insensitive game filesystem`.

---

## Próximos planos (esboço, não executar agora)

- **Plano 2 — Dados (`wolf-data`)**: `Game.dat`, DB `.project/.dat` (com LZ4 quando `byte[10]==0xC4`), `CommonEvent.dat`, `TileSetData.dat`, `.mps` (LZ4 quando `byte[20]>=0x65`); `wolf-tool info` imprime resumo do jogo. Referência: `UberWolfLib/WolfRPG/*.hpp`.
- **Plano 3 — Host + mapa**: `wolf-host` com winit + `pixels` + overlay de gamepad, `wolf-runtime` renderizando mapa/autotiles/herói, input `Buttons` + `Pointer`.
- **Plano 4 — VM básica**: comandos de evento até a tela de título.
- Depois: áudio, launcher GPUI, cobertura/saves, Android; formatos DXA v5/v6, ChaCha e chave Pro.
