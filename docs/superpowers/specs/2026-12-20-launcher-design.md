# Launcher GPUI — design (curto)

Data: 2026-12-20. Marco 6 do spec principal (`2026-12-19-wolf-player-design.md`),
tela sobre o núcleo do plano 6 (`2026-12-20-library-and-sources-design.md`).

## Intenção

Instalar, listar, iniciar e remover jogos por uma interface, sem linha de
comando. O usuário escolhe um jogo no catálogo de uma fonte (plugin) ou instala
de arquivo/pasta/URL; a capa aparece na biblioteca. Desktop agora; Android no
plano 8.

## Objetivos

- **Biblioteca**: grade de cards (capa ou placeholder, título, origem). Clique
  abre painel lateral com **Jogar** e **Remover** (confirmação).
- **Jogar**: inicia o `wolf-host <pasta do jogo>` como processo separado; o
  binário é procurado ao lado do executável do launcher.
- **Instalar**: menu com arquivo (`.zip`/`.7z`), pasta (diálogo do sistema) ou
  URL (diálogo com campo). Falha de chave → diálogo pede a chave e tenta de
  novo.
- **Explorar**: escolher a fonte, ver o catálogo com capas, paginado; **Instalar**
  escolhe o arquivo com a regra do `wolf-tool` (`pick_file`); sem escolha boa,
  lista os arquivos para o usuário escolher.
- **Progresso**: indicador enquanto baixa/extrai; notificação de sucesso/erro.
- Download/instalação em segundo plano; a tela não trava.

## Não-objetivos

- Launcher Android, tema configurável, busca, ordenação, atualização de jogos.
- Corrigir o `<C>` cru nas escolhas do runtime (plano 8).

## Abordagens

1. **Tela GPUI chamando o núcleo direto, com a cola em uma crate nova
   `wolf-sources`** — escolhida. `wolf-tool` e launcher usam a mesma cola
   (achar plugins, `pick_file`, instalar de fonte, cache de capas do catálogo).
2. Launcher chamando o `wolf-tool` como processo — descartada: parsing de
   texto, sem progresso estruturado, ruim para Android.
3. Copiar a cola para o launcher — descartada: duplicação.

## Decisões do usuário

- Design acima aprovado em 2026-12-20; GPUI Kit `1.0.0` só no launcher.
- Gerais: libs em vez de reinventar, `tracing`, commit por funcionalidade,
  sem Co-Authored-By, na `master`, sem subagent.

## Decisões do builder (corrigíveis)

- **Capas do catálogo**: baixadas pelo app para `<biblioteca>/cache/covers/`
  com as mesmas regras das capas da biblioteca (https, ≤ 5 MiB, png/jpeg/gif/
  webp). Nome do arquivo = hash da URL. Falha → placeholder. Id `cache`
  reservado como `covers`.
- **Estado testável**: lógica (lista, seleção, erros, fila de instalação) fica
  em tipos sem janela; a tela tem testes `#[gpui_kit::test]` com biblioteca em
  pasta temporária e fontes falsas.
- **Diretórios**: biblioteca = `wolf_library::default_root()`; plugins = mesma
  busca do `wolf-tool`. Variáveis `WOLF_LIBRARY`/`WOLF_PLUGINS` sobrepõem
  (para testes manuais).
- **Uma instalação por vez**: botões de instalar ficam desabilitados enquanto
  uma roda.

## Deixado para o builder

Layout exato, textos, ícones, ordem dos cards (instalação mais recente
primeiro).
