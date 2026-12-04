#!/usr/bin/env python3
"""Guarda de desempenho: conta as instruções de máquina que a GALO executa em versões pequenas
dos benchmarks e compara com a base gravada em `guarda_base.json`.

Tempo de relógio varia muito numa máquina compartilhada (como as da integração contínua); a
contagem de instruções do callgrind (valgrind) é a mesma a cada execução, então uma piora de
alguns por cento aparece com clareza. Não mede tudo (falta de cache, previsão de desvios), mas
pega a maioria das regressões: um caminho rápido que deixou de ser usado, uma cópia a mais.

    python3 benchmarks/guarda.py                # compara com a base (sai com 1 se piorou)
    python3 benchmarks/guarda.py --atualizar    # grava a base com os números atuais
    python3 benchmarks/guarda.py --testes fib,json --tolerancia 5

A GALO usada vem de `GALO` (padrão: rust/target/release/galo); o valgrind, de `VALGRIND` ou do
PATH. Só conta o que roda a partir de `galo::cli::main` (fica de fora o carregador dinâmico do
sistema, que muda de uma distribuição para outra), e com o JIT desligado (`GALO_JIT=0`): a guarda
protege o interpretador e a biblioteca; o código compilado é medido em tempo, por `rodar.py`. A versão do compilador Rust também mexe nas
contagens: a base guarda a versão usada (`_rustc`), e a integração contínua compila com ela;
ao trocar de versão, confira e regrave a base.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

PASTA = Path(__file__).resolve().parent
RAIZ = PASTA.parent
BASE = PASTA / "guarda_base.json"

# teste -> trocas que diminuem o programa (o algoritmo continua o mesmo)
REDUCOES = {
    "fib": [("fib(30)", "fib(20)")],
    "arvores": [("defina n como 14", "defina n como 8")],
    "fannkuch": [("defina n como 9", "defina n como 7")],
    "nbody": [("defina passos como 50000", "defina passos como 1000")],
    "espectral": [("defina n como 150", "defina n como 40")],
    "mandelbrot": [("contar(250)", "contar(60)")],
    "crivo": [("crivo(2000000)", "crivo(100000)")],
    "knucleotide": [("gerar_dna(200000)", "gerar_dna(10000)")],
    "pidigits": [("pi_dígitos(1000)", "pi_dígitos(200)")],
    "regex": [("gerar_dna(300000)", "gerar_dna(20000)")],
    "json": [("montar(20000)", "montar(1000)")],
    "palavras": [("gerar_texto(300000)", "gerar_texto(20000)")],
    "ordenar": [("defina n como 400000", "defina n como 20000")],
    "partida": [],
}


def galo() -> str:
    return os.environ.get("GALO") or str(RAIZ / "rust" / "target" / "release" / "galo")


def valgrind() -> str:
    return os.environ.get("VALGRIND") or "valgrind"


def versao_rustc():
    try:
        r = subprocess.run(["rustc", "--version"], capture_output=True, text=True)
        return r.stdout.split()[1] if r.returncode == 0 else None
    except OSError:
        return None


def programa_reduzido(teste: str, destino: Path) -> Path:
    fonte = (PASTA / teste / "programa.galo").read_text(encoding="utf-8")
    for velho, novo in REDUCOES[teste]:
        if velho not in fonte:
            raise SystemExit(f"guarda: '{velho}' não aparece em {teste}/programa.galo (atualize REDUCOES)")
        fonte = fonte.replace(velho, novo)
    arq = destino / f"{teste}.galo"
    arq.write_text(fonte, encoding="utf-8")
    return arq


def contar(arq: Path) -> int:
    with tempfile.TemporaryDirectory() as tmp:
        r = subprocess.run(
            [
                valgrind(),
                "--tool=callgrind",
                "--toggle-collect=galo::cli::main",
                f"--callgrind-out-file={tmp}/cg.out",
                galo(),
                str(arq),
            ],
            cwd=arq.parent,
            capture_output=True,
            text=True,
            # o interpretador (o JIT compila durante a execução, e a contagem da compilação muda
            # com a versão do Cranelift; o desempenho dele é medido em tempo, por rodar.py)
            env=dict(os.environ, GALO_JIT="0"),
        )
    if r.returncode != 0:
        raise SystemExit(f"guarda: {arq.name} falhou (código {r.returncode}):\n{r.stderr[-2000:]}")
    m = re.search(r"Collected\s*:\s*(\d+)", r.stderr)
    if not m:
        raise SystemExit(f"guarda: não achei a contagem do callgrind para {arq.name}:\n{r.stderr[-2000:]}")
    return int(m.group(1))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--atualizar", action="store_true", help="grava a base com as contagens atuais")
    ap.add_argument("--testes", help="lista separada por vírgulas (padrão: todos)")
    ap.add_argument("--tolerancia", type=float, default=8.0, help="piora máxima aceita, em %% (padrão 8)")
    a = ap.parse_args()
    testes = a.testes.split(",") if a.testes else list(REDUCOES)
    base = json.loads(BASE.read_text(encoding="utf-8")) if BASE.exists() else {}
    rustc = versao_rustc()
    if base.get("_rustc") and rustc and base["_rustc"] != rustc:
        print(f"aviso: a base foi gravada com rustc {base['_rustc']}, e esta GALO talvez tenha sido compilada com {rustc}")
    novos = {}
    piorou = []
    print(f"{'teste':12s} {'base':>14s} {'agora':>14s}   variação")
    with tempfile.TemporaryDirectory() as tmp:
        for t in testes:
            n = contar(programa_reduzido(t, Path(tmp)))
            novos[t] = n
            b = base.get(t)
            if b:
                v = 100.0 * (n - b) / b
                marca = "  << piorou" if v > a.tolerancia else ""
                print(f"{t:12s} {b:14,d} {n:14,d}   {v:+6.1f}%{marca}".replace(",", "."))
                if v > a.tolerancia:
                    piorou.append(t)
            else:
                print(f"{t:12s} {'—':>14s} {n:14,d}".replace(",", "."))
    if a.atualizar:
        base.update(novos)
        if rustc:
            base["_rustc"] = rustc
        BASE.write_text(json.dumps(base, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"base gravada em {BASE.relative_to(RAIZ)}")
        return 0
    if piorou:
        print(f"\nPiora acima de {a.tolerancia:g}% em: {', '.join(piorou)}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
