# GALO nativa (Rust)

Esta pasta é a implementação principal da GALO: o executável `galo`, com o compilador, a
máquina virtual, a biblioteca padrão, o REPL e o servidor de linguagem (LSP) num único programa
nativo, sem dependências em tempo de execução. É ele que os instaladores distribuem.

O pacote Python em `galo/` continua no repositório como **implementação de referência**: a
nativa precisa se comportar exatamente igual a ela (mesmo bytecode, mesmas mensagens de erro,
mesma saída), e os testes conferem isso automaticamente.

## Compilar

```bash
cd rust
cargo build --release          # gera rust/target/release/galo
./target/release/galo executar ../examples/fibonacci.galo
```

Precisa do Rust (https://rustup.rs) e de um compilador C (o SQLite é compilado junto).

## Organização

| Arquivo | Papel |
|---------|-------|
| `main.rs`, `cli.rs` | o comando `galo` (executar, compilar, rodar, verificar, desmontar, tokens, ast, repl, lsp, extensao, abrir) |
| `compilador/` | léxico (`lexer.rs`), sintático (`parser.rs`), AST, análise semântica (`semantica.rs`), tipos, módulos importados e gerador de bytecode (`codegen.rs`) |
| `bytecode.rs` | instruções, formato `.galoc` (leitura, gravação, verificação) e desmontador |
| `vm.rs` | a máquina virtual: laço principal, chamadas, erros com linha e rastro, `tente`/`capture`, módulos |
| `valores.rs`, `ops.rs` | os valores da linguagem e a semântica das operações |
| `num.rs`, `exata.rs` | inteiros de qualquer tamanho, decimais com arredondamento correto e as funções matemáticas exatas (os mesmos bits da VM do navegador) |
| `coletor.rs` | coletor de ciclos (libera estruturas que apontam para si mesmas) |
| `stdlib/` | as 126 funções internas: textos, listas, mapas, matemática, JSON, arquivos, tempo, segurança, modelos HTML, SQLite, servidor e cliente HTTP |
| `repl.rs`, `lsp.rs`, `editores.rs` | modo interativo, servidor de linguagem e instalação da extensão nos editores |

## Desempenho

A máquina virtual é uma máquina de pilha com quadros explícitos (a recursão da GALO não usa a
pilha do sistema). Inteiros de até 64 bits e decimais têm caminho rápido em todas as operações;
inteiros maiores passam automaticamente para precisão arbitrária. Variáveis globais e campos de
registro são resolvidos por posição, com cache. O servidor web atende as conexões em várias
threads (HTTP/1.1 com keep-alive) enquanto o código GALO roda numa só.

Na primeira execução de cada função, `bytecode::profundidade_pilha` analisa o fluxo do código e
calcula quantos operandos ela empilha no máximo, recusando bytecode que desequilibre a pilha. Com
isso o laço principal (`Vm::rodar`) reserva o espaço uma vez por quadro e empilha e desempilha sem
conferências. `tests/test_nativo.py` confere que bytecode adulterado vira erro interno, nunca uma
queda. Compilado em modo de depuração (`cargo build`), cada empilhamento volta a ser conferido
(`debug_assert!`), e a suíte pode rodar assim com `GALO_RUST=rust/target/debug/galo`.

Para medir onde o tempo vai, o callgrind do Valgrind funciona bem com um binário que tenha as
tabelas de linhas: `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only cargo build --release`.

## Testes

Os testes ficam em `tests/` e são os mesmos da implementação de referência:

```bash
cd tests
python3 -m unittest test_nativo          # equivalência: milhares de programas, bit a bit
GALO_IMPL=rust python3 -m unittest discover   # toda a suíte usando o galo nativo
```

Com `GALO_IMPL=rust`, os testes que executam programas, verificam erros de compilação ou chamam
o comando `galo` passam a usar o executável nativo (`rust/target/release/galo`, ou o caminho em
`GALO_RUST`).
