# Instaladores da GALO

Instaladores de verdade para **Windows, macOS e Linux**: a pessoa baixa um arquivo, dá dois
cliques e pronto. Não é preciso ter Python nem baixar o repositório.

**Baixar:** https://github.com/JoaoPauloCMark/GALO/releases/latest

| Sistema | Arquivo | Instala em |
|---------|---------|------------|
| Windows 10 e 11 | `GALO-Instalador-Windows.exe` | `%LOCALAPPDATA%\Programs\GALO` (só para o usuário, sem administrador) |
| macOS (Apple Silicon) | `GALO-Instalador-macOS-AppleSilicon.pkg` | `/usr/local/bin/galo` (e `/usr/local/share/galo`) |
| macOS (Intel) | `GALO-Instalador-macOS-Intel.pkg` | `/usr/local/bin/galo` (e `/usr/local/share/galo`) |
| Linux (com janela) | `GALO-Instalador-Linux` | a pasta escolhida (padrão `~/.local/share/galo`) e `~/.local/bin/galo` (sem root) |
| Ubuntu, Debian, Mint... | `galo-linux-amd64.deb` | `/usr/bin/galo` (e `/usr/share/galo`) |
| Qualquer Linux | `galo-linux-x64.tar.gz` → `sh instalar.sh` | `~/.local/share/galo` e `~/.local/bin/galo` (sem root) |

## Como são as telas

* **Windows:** assistente em português (boas-vindas, licença, componentes, escolha da pasta,
  progresso e conclusão), com o galinho na lateral e no cabeçalho.
* **macOS:** o Instalador do sistema, com o galinho ao fundo, boas-vindas, licença e conclusão.
* **Linux:** `GALO-Instalador-Linux`, uma janela própria (feita em Rust com egui, em
  [`interface/`](interface/)): pasta de instalação com "Escolher…", opções (comando no PATH,
  arquivos `.galo`, extensão nos editores), progresso e conclusão. Rodado de novo, oferece
  reinstalar ou desinstalar. Funciona em Wayland e X11, com glibc 2.28 ou mais nova (Debian 10,
  Ubuntu 18.10, Fedora 29, RHEL 8 em diante). Como todo programa baixado da internet, precisa
  virar executável antes do primeiro uso: botão direito → Propriedades → "Executar como programa",
  ou `chmod +x GALO-Instalador-Linux`. Sem tela (servidores, SSH):
  `./GALO-Instalador-Linux --sem-interface` (veja `--ajuda`).

## O que cada instalador faz

* Instala **um único executável nativo**, `galo` (`galo.exe` no Windows), com o compilador, a
  máquina virtual, a biblioteca padrão, o REPL e o servidor de linguagem. Ele é feito em Rust a
  partir de [`rust/`](../rust/) e não depende de Python nem de nenhuma outra instalação. No Linux,
  o executável é estático (musl) e roda em qualquer distribuição. Junto vão só a extensão para
  editores (`galo.vsix`), os ícones e a licença: o pacote do Linux tem cerca de 4 MB.
* Ao atualizar uma versão antiga (que trazia um Python próprio), o instalador apaga o Python que
  ela tinha deixado.
* Coloca o comando **`galo`** no PATH: funciona em qualquer pasta, em qualquer projeto.
* Faz o sistema **reconhecer os arquivos `.galo`** (e `.galoc`):
  * Windows: ícone da GALO; dois cliques executam o programa (`galo abrir`, que espera um Enter
    antes de fechar a janela); botão direito → *Editar* abre no Bloco de Notas;
  * Linux: tipo `text/x-galo` com ícone e a opção *Abrir com GALO*;
  * macOS: pelo editor de código (abaixo).
* Instala a **extensão para editores** (VS Code, Cursor, VSCodium, Windsurf) nos que estiverem
  instalados: cores, autocompletar, erros enquanto se digita. Se o editor for instalado depois,
  basta rodar `galo extensao`.
* Aparece em **Aplicativos instalados** (Windows) para desinstalar. No Linux, `sudo apt remove galo`
  ou `sh instalar.sh --desinstalar`; no macOS, `sudo rm -rf /usr/local/bin/galo /usr/local/share/galo`.

## Como os instaladores são gerados

O workflow [`.github/workflows/instaladores.yml`](../.github/workflows/instaladores.yml) roda a cada
push no `main` que mexa na linguagem: constrói os instaladores, **instala e testa cada um** num
Windows, num Mac Apple Silicon, num Mac Intel e num Ubuntu (executando [`teste.galo`](teste.galo),
rodando o teste de equivalência `tests/test_nativo.py` com o executável instalado e conferindo PATH,
associação de arquivos e desinstalação) e publica uma **Release**. A Release é
criada quando a versão em `galo/__init__.py` ainda não tem uma; para publicar uma nova, aumente a
versão. Para regerar os arquivos de uma Release existente, rode o workflow à mão marcando
*substituir*.

Para gerar localmente:

```bash
python3 instalador/construir.py linux-x64 windows-x64   # no Linux (precisa do makensis, pacote nsis)
python3 instalador/construir.py macos-arm64 macos-x64   # no macOS
python3 instalador/construir.py linux-x64 --binario linux-x64=rust/target/release/galo  # com um galo já compilado
```

O instalador gráfico do Linux é compilado com o `cargo` em `interface/`; com
`GALO_INTERFACE_GLIBC=2.28` (como no CI), usa o [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)
para funcionar em distribuições mais antigas. `interface/target/release/galo-instalador --captura PASTA`
grava as telas em PNG.

O executável de cada sistema é compilado com o `cargo` (`cargo build --release --target ...`):
é preciso o [Rust](https://rustup.rs) com os alvos instalados (`rustup target add
x86_64-unknown-linux-musl x86_64-pc-windows-gnu`, mais o `musl-tools` e o `mingw-w64` no Linux;
no macOS, `aarch64-apple-darwin` e `x86_64-apple-darwin`). Os arquivos vão para `dist/instaladores/`.

| Arquivo | Papel |
|---------|-------|
| `construir.py` | monta tudo: compila o `galo` nativo de cada sistema, empacota a extensão e gera cada instalador |
| `windows/galo.nsi` | instalador do Windows (NSIS), em português |
| `windows/boas-vindas.bmp`, `windows/cabecalho.bmp` | arte do galinho no assistente do Windows |
| `interface/` | o instalador gráfico do Linux (Rust + egui); a GALO vai anexada ao final do executável |
| `windows/caminho.ps1` | o ajuste do PATH do usuário |
| `macos/` | script de pós-instalação, textos e fundo (`recursos/fundo.png`) do instalador do macOS |
| `linux/` | tipo de arquivo, atalho "Abrir com GALO" e o `instalar.sh` do `.tar.gz` |
| `icones/` | ícone da GALO (SVG, PNG e ICO) |
| `teste.galo` | verificação rápida de uma instalação |

## Assinatura digital

Os instaladores ainda não são assinados (isso exige certificados pagos: um de *code signing* para
o Windows e a conta de desenvolvedor da Apple para o macOS). Por isso:

* **Windows:** pode aparecer "O Windows protegeu o computador" → *Mais informações* → *Executar assim mesmo*.
* **macOS:** se o instalador for bloqueado, abra *Ajustes do Sistema → Privacidade e Segurança* e
  clique em *Abrir Mesmo Assim*.
