# Benchmarks da GALO

Programas de desempenho clássicos (vários do [Computer Language Benchmarks Game](https://benchmarksgame-team.pages.debian.net/benchmarksgame/))
e tarefas comuns, escritos em GALO e em outras sete linguagens com **o mesmo algoritmo, o mesmo
tamanho e a mesma saída**. Os resultados aparecem na página
[Benchmarks](https://joaopaulocmark.github.io/GALO/benchmarks) do site.

| Pasta | O que mede |
|-------|------------|
| `fib` | chamadas de função: fib(30) ingênuo |
| `arvores` | alocação e recursão: binary-trees de profundidade 14 |
| `fannkuch` | listas e laços: fannkuch-redux(9) |
| `nbody` | decimais e campos de registros: 50 mil passos de 5 planetas |
| `espectral` | decimais e chamadas: spectral-norm(150) |
| `mandelbrot` | decimais em laços apertados: grade 250×250 |
| `crivo` | lista de booleanos: primos até 2 milhões |
| `knucleotide` | mapas com chaves de texto: frequência de trechos de DNA |
| `pidigits` | inteiros sem limite: 1000 dígitos de pi |
| `regex` | expressões regulares: buscas e trocas num texto de 300 mil letras |
| `json` | escrever e ler JSON com 20 mil objetos |
| `palavras` | dividir texto e contar num mapa: 300 mil palavras |
| `ordenar` | ordenar 400 mil inteiros |
| `partida` | iniciar, imprimir e encerrar |

Cada pasta tem `programa.<extensão>` em cada linguagem (`galo`, `c`, `cpp`, `rs`, `go`, `js`, `py`,
`rb`) e `saida.txt`, a saída que todos precisam imprimir byte a byte. A referência é o
`programa.py`. Os números pseudoaleatórios vêm do mesmo gerador em todas as linguagens
(`semente = (semente × 3877 + 29573) mod 139968`, a partir de 42), só com inteiros.

Regras: uma thread, só a biblioteca padrão de cada linguagem, sem atalhos no algoritmo (as
árvores são alocadas nó a nó, a ordenação usa a função padrão). Onde a biblioteca padrão não tem o
recurso, o programa não existe: inteiros grandes e JSON em C e C++; inteiros grandes, JSON e
expressões regulares em Rust. Em C, `regex` usa PCRE2.

## Como rodar

```bash
python3 benchmarks/rodar.py                                   # todas as linguagens encontradas
python3 benchmarks/rodar.py --linguagens galo,python --testes fib,nbody
python3 benchmarks/rodar.py --versoes v0.2.0,v0.3.0,v0.3.1    # + linha do tempo da GALO
```

O resultado vai para `site/dados/benchmarks.json` (mude com `--saida`). Para cada programa: compila
(C, C++, Rust, Go e o `.galoc` da GALO), confere a saída, roda uma vez sem medir e depois cinco
vezes, e guarda a mediana do tempo de parede do processo inteiro e o maior pico de memória (RSS).
Tudo num único processador lógico. As ferramentas vêm do PATH ou das variáveis `GCC`, `GXX`,
`RUSTC`, `GO`, `NODE`, `RUBY`, `PYTHON` e `GALO` (o executável nativo; o padrão é
`rust/target/release/galo`).

As versões antigas da GALO são montadas a partir das tags do git em `benchmarks/.construcao/`: a
0.2.0 roda na VM em Python; da 0.3.0 em diante, o `cargo` compila a VM nativa de cada uma.

## Guarda de desempenho

`guarda.py` roda versões pequenas dos mesmos programas sob o callgrind (valgrind) e compara a
quantidade de instruções de máquina executadas com a base em `guarda_base.json`. Ao contrário do
tempo, essa contagem é a mesma a cada execução, então uma piora de poucos por cento aparece mesmo
numa máquina compartilhada. O workflow `.github/workflows/desempenho.yml` roda o guarda a cada
mudança em `rust/` e falha se algum teste piorar mais de 8%.

```bash
python3 benchmarks/guarda.py                 # compara com a base
python3 benchmarks/guarda.py --atualizar     # grava a base (depois de uma melhora, por exemplo)
```

A contagem não vê tudo: faltas de cache e esperas do processador não mudam o número de
instruções. Ela pega a maioria das regressões (um caminho rápido que deixou de ser usado, uma
cópia a mais); os tempos de verdade continuam vindo de `rodar.py`.
