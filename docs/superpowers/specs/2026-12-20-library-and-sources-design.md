# Biblioteca de jogos e fontes em plugins WebAssembly — design

Data: 2026-12-20. Complementa `2026-12-19-wolf-player-design.md` (marco 6).

## Intenção

O usuário quer instalar jogos Wolf sem sair do app: escolher um jogo num
catálogo ("repositório") e o app baixa, descriptografa e instala. Também quer
instalar de um link direto ou de um arquivo/pasta local. Cada catálogo é um
**plugin WebAssembly**, para que novas fontes entrem sem recompilar o app. O
primeiro plugin é o do **itch.io** (jogos gratuitos com a tag
`wolf-rpg-editor`), usado para testar o mecanismo.

## Objetivos

- Instalar jogo de: pasta local, arquivo `.zip`/`.7z` local, URL de arquivo.
- Fontes como plugins `.wasm` (component model): listar jogos de um catálogo,
  detalhar um jogo, resolver o link de download de um arquivo.
- Plugin `itch` funcional: listar os jogos gratuitos da tag, baixar e instalar
  um deles de ponta a ponta.
- Biblioteca: listar instalados (título, origem, versão, capa), remover.
- Capa: baixar a imagem de capa do jogo quando a fonte fornece (`game.cover`)
  ou o usuário passa `--cover <url>`; a launcher do plano 7 mostra essa capa.
- Tudo usável e testável sem janela (CLI no `wolf-tool`); a tela GPUI vem no
  plano seguinte e só consome este núcleo.

## Não-objetivos

- UI GPUI (plano 7).
- Jogos pagos, login em lojas, chaves de API.
- `.rar` e instaladores `.exe` (exigem código C / execução nativa).
- Atualização automática de jogos instalados; loja de plugins.

## Anti-objetivos

- Plugin com acesso livre à rede, ao disco ou ao processo. O plugin só vê o
  que o host entrega.
- Embutir fontes de pirataria. O app traz apenas o plugin `itch`; o usuário
  adiciona outros por conta própria.
- Executar qualquer coisa baixada (patches, `.exe`). O app só extrai arquivos.

## Abordagens consideradas

1. **wasmtime + component model (WIT)** — **escolhida pelo usuário.** Interface
   tipada gerada dos dois lados (`wasmtime::component::bindgen!` no host,
   `wit-bindgen` no plugin). Android aarch64 é tier 2 no wasmtime. Custo:
   binário alguns MB maior.
2. extism — HTTP com allowlist pronto, mas sem host Rust documentado para
   Android (o projeto indica o SDK Java/Chicory).
3. wasmi — interpretador puro e portátil, sem component model; interface
   teria de ser manual (bytes + JSON).

## Arquitetura

```
crates/
  wolf-library/   Biblioteca: instalar de pasta/arquivo/URL, extrair zip/7z,
                  descriptografar (.wolf → arquivos soltos, via wolf-archive),
                  validar Game.dat, registro dos jogos (JSON), remover.
  wolf-plugin/    Host wasmtime: carrega plugin .wasm + manifesto, fornece a
                  importação `http` restrita aos domínios do manifesto, com
                  cookies por plugin; expõe Source { catalog, details,
                  resolve }.
  wolf-tool/      Novos comandos: sources, catalog, install, games, remove.
plugins/
  wit/source.wit  Interface (world `source`).
  itch/           Plugin itch.io (crate cdylib, alvo wasm32-wasip2),
                  workspace próprio (fora de crates/*).
```

Dependências apontam para baixo: `wolf-tool → wolf-library, wolf-plugin`;
`wolf-plugin` não conhece `wolf-library` (a CLI e, depois, o launcher ligam os
dois: plugin resolve URL → biblioteca instala da URL).

### Interface do plugin (WIT, esboço)

```wit
package wolf:source@0.1.0;

interface http {
  record request { method: string, url: string, headers: list<tuple<string, string>>, body: option<list<u8>> }
  record response { status: u16, headers: list<tuple<string, string>>, body: list<u8> }
  fetch: func(req: request) -> result<response, string>;
}

interface types {
  record game { id: string, title: string, author: string, cover: option<string>, page: string, version: option<string>, platforms: list<string> }
  record file { id: string, name: string, size: option<u64>, platforms: list<string> }
  record download { url: string, file-name: string, headers: list<tuple<string, string>> }
}

world source {
  import http;
  use types.{game, file, download};
  export catalog: func(page: u32) -> result<list<game>, string>;
  export files: func(game-id: string) -> result<list<file>, string>;
  export resolve: func(game-id: string, file-id: string) -> result<download, string>;
}
```

### Manifesto do plugin

`<plugin>.toml` ao lado do `.wasm`: `id`, `name`, `version`,
`allowed_hosts` (ex.: `["itch.io", "*.itch.io", "*.r2.cloudflarestorage.com"]`).
O host recusa `fetch` para domínio fora da lista e só aceita `https`.

### Fluxo de instalação a partir de fonte

```
catalog(page) → usuário escolhe jogo → files(id) → escolhe arquivo (Windows)
→ resolve(id, file) → Download { url, headers }
→ wolf-library baixa a URL (host faz o GET, não o plugin; link do itch vale 60 s)
→ extrai zip/7z num diretório temporário → acha a raiz do jogo (pasta com
  Game.exe/Data ou Data.wolf) → descriptografa → valida Game.dat
→ move para <biblioteca>/<id>/ → baixa a capa (se houver) para
  <biblioteca>/covers/<id>.<ext>
→ registra { id, title, source, version, cover, installed_at }
```

### Fluxo do itch (verificado em 2026-12-20)

1. Catálogo: `GET https://itch.io/games/free/tag-wolf-rpg-editor.xml` (RSS,
   34 itens: título, imagem, preço, plataformas, datas). Paginação via `?page=N`.
2. Arquivos: `GET <página do jogo>` → `csrf_token` + cookie →
   `POST <jogo>/download_url` (form `csrf_token`) → `{url}` da página de
   download assinada → `GET` nela → `data-upload_id`, nome, tamanho, plataforma.
3. Resolver: `POST <jogo>/file/<upload_id>` (form `csrf_token`, cabeçalho
   `X-Requested-With: XMLHttpRequest`, `Referer` = página de download) →
   `{url}` de CDN (Cloudflare R2, expira em 60 s, aceita só GET).

Testado manualmente com curl: `Credits.txt` (1,2 kB) de um jogo Wolf gratuito
baixado com sucesso. Jogos pagos não devolvem `url` em `download_url`; o
plugin reporta "jogo pago, não suportado".

## Decisões do usuário

- Baixar a capa do jogo na biblioteca (pedido em 2026-12-20).
- Fontes como plugins WebAssembly; motor wasmtime com component model.
- Opções 1 (fontes/repositório) e 3 (link/arquivo local); itch.io como
  primeiro plugin.
- Gerais (spec principal): libs em vez de reinventar; `tracing` para log;
  commit por funcionalidade, sem Co-Authored-By, na `master`.

## Decisões de projeto (do builder, corrigíveis)

- **Divisão**: este núcleo é o plano 6; a tela GPUI é o plano 7.
- **HTTP do host**: `ureq` (Rust puro com rustls, funciona no Android), com
  jar de cookies por plugin em memória.
- **Extração**: crates `zip` e `sevenz-rust2`. `.rar` → erro claro.
- **Plugins embutidos**: o `itch.wasm` é compilado à parte e copiado para
  `plugins/dist/`; o app procura plugins em `<dados do app>/plugins/` e no
  diretório de distribuição. Testes de integração do host usam o `.wasm`
  compilado; testes do parsing do itch rodam nativos com páginas salvas.
- **Testes de rede**: só com `WOLF_TEST_NETWORK=1` (como o
  `WOLF_TEST_EXTRACTED`).
- **Diretório da biblioteca**: `dirs::data_dir()/yellow-wolf/games` no
  desktop, configurável por `--library`; no Android será o armazenamento
  interno (plano 8).
- **Chave Pro**: usa o que `wolf-archive` já faz; se falhar, a instalação
  aceita `--key` e o erro diz isso.
- **WASI**: plugin `wasm32-wasip2` importa interfaces WASI básicas (stdio,
  relógio, random); o host liga `wasmtime-wasi` com contexto vazio — sem
  diretórios pré-abertos, sem sockets, sem variáveis de ambiente.
- **Limites do plugin**: fuel/epoch do wasmtime para cortar plugin travado;
  corpo de resposta máximo 16 MiB para o plugin (o arquivo do jogo não passa
  pelo plugin).

- **Capa**: baixada pelo host (não pelo plugin), só `https`, até 5 MiB,
  `Content-Type: image/*` (png, jpeg, gif, webp; extensão vem do tipo).
  Guardada em `<biblioteca>/covers/<id>.<ext>`, fora da pasta do jogo;
  `Installed.cover` guarda o caminho relativo. Falha da capa só gera
  `tracing::warn` — o jogo continua instalado. `remove` apaga a capa.
  Instalação local/URL só tem capa com `--cover <url>`; jogos Wolf não têm
  imagem de capa padrão nos dados.

## Fica para o builder

Nomes internos, formato exato do registro JSON, layout dos comandos da CLI,
como detectar a raiz do jogo dentro do arquivo extraído.
