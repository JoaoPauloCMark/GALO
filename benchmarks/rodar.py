"""Roda a suíte de benchmarks da GALO e de outras linguagens e grava os resultados em JSON.

    python3 benchmarks/rodar.py                       # todas as linguagens encontradas
    python3 benchmarks/rodar.py --linguagens galo,python --testes fib,nbody
    python3 benchmarks/rodar.py --versoes v0.2.0,v0.3.0,v0.3.1   # linha do tempo da GALO

Cada teste é uma pasta com `programa.<extensão>` em cada linguagem e `saida.txt` (a saída
esperada, a mesma para todas). Para cada teste e linguagem: compila (se for o caso), confere a
saída, roda `--aquecimento` vez(es) sem medir e depois `--repeticoes` vezes, e guarda a mediana do
tempo de parede e o maior pico de memória residente (RSS). Tudo roda num único processador lógico
(o primeiro disponível), um programa por vez.

Quem mede é um programa pequeno em C (medir.c, compilado na primeira vez): ele cria o processo,
espera e informa o tempo e o pico de RSS. Medindo direto do Python, o filho herdaria a memória do
interpretador antes do exec, e todo pico abaixo de ~18 MiB sairia errado. Sem compilador C, a
medição de memória fica de fora.

Ferramentas: as do PATH, ou as indicadas em GCC, GXX, RUSTC, GO, NODE, RUBY, PYTHON e GALO (o
executável nativo; o padrão é rust/target/release/galo). As versões antigas da GALO são montadas
a partir das tags do git em benchmarks/.construcao/ (a 0.2.0 roda na VM em Python; da 0.3.0 em
diante, compiladas com o cargo).
"""

import argparse
import datetime
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

AQUI = os.path.dirname(os.path.abspath(__file__))
RAIZ = os.path.dirname(AQUI)
CONSTRUCAO = os.path.join(AQUI, ".construcao")

# Nome de cada teste na página e o que ele exercita.
TESTES = {
    "fib": ("Recursão (fib)", "fib(30) ingênuo: 1,6 milhão de chamadas de função"),
    "arvores": ("Árvores binárias", "binary-trees: criar e percorrer 3 milhões de nós"),
    "fannkuch": ("Fannkuch", "fannkuch-redux(9): permutações e inversões em listas"),
    "nbody": ("N-corpos", "n-body: 50 mil passos de 5 planetas, com decimais e campos"),
    "espectral": ("Norma espectral", "spectral-norm(150): decimais e chamadas de função"),
    "mandelbrot": ("Mandelbrot", "grade 250×250, até 50 iterações por ponto"),
    "crivo": ("Crivo de Eratóstenes", "primos até 2 milhões numa lista de booleanos"),
    "knucleotide": ("K-nucleotídeo", "frequência de trechos de DNA num mapa de textos"),
    "pidigits": ("Dígitos de pi", "1000 dígitos de pi com inteiros sem limite"),
    "regex": ("Expressões regulares", "buscas e trocas num texto de 300 mil letras"),
    "json": ("JSON", "escrever e ler um documento com 20 mil objetos"),
    "palavras": ("Contagem de palavras", "dividir 300 mil palavras e contar num mapa"),
    "ordenar": ("Ordenação", "ordenar 400 mil inteiros"),
    "partida": ("Partida", "iniciar, imprimir um texto e encerrar"),
}


def ferramenta(var, nome):
    return os.environ.get(var) or shutil.which(nome)


def versao_de(cmd, padrao=r"(\d+\.\d+(?:\.\d+)?)"):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return None
    achado = re.search(padrao, r.stdout + r.stderr)
    return achado.group(1) if achado else None


class Linguagem:
    """Como compilar e rodar os programas de uma linguagem."""

    def __init__(self, ident, nome, extensao, versao, compilar=None, rodar=None):
        self.ident, self.nome, self.extensao, self.versao = ident, nome, extensao, versao
        self.compilar = compilar  # (fonte, destino) -> lista de argumentos, ou None
        self.rodar = rodar  # (fonte ou executável) -> lista de argumentos


def linguagens_disponiveis(galo):
    langs = []
    gcc, gxx, rustc = ferramenta("GCC", "gcc"), ferramenta("GXX", "g++"), ferramenta("RUSTC", "rustc")
    go, node, ruby = ferramenta("GO", "go"), ferramenta("NODE", "node"), ferramenta("RUBY", "ruby")
    python = os.environ.get("PYTHON") or sys.executable
    if galo and os.path.isfile(galo):
        v = versao_de([galo, "--versao"])
        langs.append(Linguagem("galo", "GALO", "galo", v,
                               compilar=lambda f, d: [galo, "compilar", f, "-o", d],
                               rodar=lambda d: [galo, "rodar", d]))
    if gcc:
        langs.append(Linguagem("c", "C", "c", "GCC " + (versao_de([gcc, "--version"]) or "?"),
                               compilar=lambda f, d: [gcc, "-O2", "-std=c17", f, "-o", d, "-lm", "-lpcre2-8"],
                               rodar=lambda d: [d]))
    if gxx:
        langs.append(Linguagem("cpp", "C++", "cpp", "G++ " + (versao_de([gxx, "--version"]) or "?"),
                               compilar=lambda f, d: [gxx, "-O2", "-std=c++17", f, "-o", d],
                               rodar=lambda d: [d]))
    if rustc:
        langs.append(Linguagem("rust", "Rust", "rs", versao_de([rustc, "--version"]),
                               compilar=lambda f, d: [rustc, "-C", "opt-level=3", "--edition", "2021", f, "-o", d],
                               rodar=lambda d: [d]))
    if go:
        langs.append(Linguagem("go", "Go", "go", versao_de([go, "version"]),
                               compilar=lambda f, d: [go, "build", "-o", d, f],
                               rodar=lambda d: [d]))
    if node:
        langs.append(Linguagem("javascript", "JavaScript", "js", "Node " + (versao_de([node, "--version"]) or "?"),
                               rodar=lambda f: [node, f]))
    if python:
        langs.append(Linguagem("python", "Python", "py", versao_de([python, "--version"]),
                               rodar=lambda f: [python, "-I", f]))
    if ruby:
        langs.append(Linguagem("ruby", "Ruby", "rb", versao_de([ruby, "--version"]),
                               rodar=lambda f: [ruby, f]))
    return langs


_MEDIDOR = []


def medidor():
    """Caminho do medidor nativo (compilado uma vez), ou None se não há compilador C."""
    if not _MEDIDOR:
        exe = os.path.join(CONSTRUCAO, "medir")
        cc = ferramenta("CC", "cc") or ferramenta("GCC", "gcc")
        fonte = os.path.join(AQUI, "medir.c")
        if not os.path.isfile(exe) or os.path.getmtime(exe) < os.path.getmtime(fonte):
            os.makedirs(CONSTRUCAO, exist_ok=True)
            if not cc or subprocess.run([cc, "-O2", fonte, "-o", exe], capture_output=True).returncode != 0:
                exe = None
        _MEDIDOR.append(exe)
    return _MEDIDOR[0]


def executar(cmd, env=None):
    """Roda um programa num processo novo e devolve (ms, pico RSS em MiB ou None, código, saída)."""
    m = medidor()
    if m:
        with tempfile.NamedTemporaryFile() as saida:
            r = subprocess.run([m, saida.name, *cmd], capture_output=True, text=True, env=env or os.environ)
            ns, rss, codigo = r.stdout.split()
            texto = open(saida.name, encoding="utf-8", errors="replace").read()
        div = 1024 * 1024 if sys.platform == "darwin" else 1024
        return int(ns) / 1e6, int(rss) / div, int(codigo), texto
    with tempfile.TemporaryFile() as saida:
        nulo = os.open(os.devnull, os.O_WRONLY)
        acoes = [(os.POSIX_SPAWN_DUP2, saida.fileno(), 1), (os.POSIX_SPAWN_DUP2, nulo, 2)]
        inicio = time.perf_counter_ns()
        pid = os.posix_spawnp(cmd[0], cmd, env or os.environ, file_actions=acoes)
        _, status, uso = os.wait4(pid, 0)
        fim = time.perf_counter_ns()
        os.close(nulo)
        saida.seek(0)
        texto = saida.read().decode("utf-8", "replace")
    # posix_spawn: o filho compartilha a memória deste processo até o exec, então o pico não vale
    return (fim - inicio) / 1e6, None, os.waitstatus_to_exitcode(status), texto


def medir(cmd, esperado, aquecimento, repeticoes, env=None, limite_lento=20.0):
    """Mediana do tempo e maior RSS; None se a saída não for a esperada. Um programa que leva mais
    de `limite_lento` segundos no aquecimento não roda de novo: o aquecimento vale como a medida."""
    tempos, picos = [], []
    for _ in range(aquecimento):
        ms, rss, codigo, texto = executar(cmd, env)
        if codigo != 0 or texto != esperado:
            return None, f"saída diferente da esperada (código {codigo})"
        if ms > limite_lento * 1000:
            tempos.append(ms)
            picos.append(rss)
            break
    for _ in range(0 if tempos else repeticoes):
        ms, rss, codigo, texto = executar(cmd, env)
        if codigo != 0 or texto != esperado:
            return None, f"saída diferente da esperada (código {codigo})"
        tempos.append(ms)
        picos.append(rss)
        if ms > limite_lento * 1000:
            break
    memoria = None if None in picos else round(max(picos), 2)
    return {"ms": round(statistics.median(tempos), 3), "min_ms": round(min(tempos), 3),
            "mem_mib": memoria, "execucoes": len(tempos)}, None


def preparar(lang, teste, pasta_construcao):
    """Compila o programa do teste (se a linguagem compila) e devolve o comando para rodá-lo."""
    fonte = os.path.join(AQUI, teste, f"programa.{lang.extensao}")
    if not os.path.isfile(fonte):
        return None, None
    if lang.compilar is None:
        return lang.rodar(fonte), None
    os.makedirs(pasta_construcao, exist_ok=True)
    destino = os.path.join(pasta_construcao, f"{teste}.{'galoc' if lang.ident == 'galo' else 'bin'}")
    cmd = lang.compilar(fonte, destino)
    env = dict(os.environ, GOCACHE=os.path.join(CONSTRUCAO, "gocache"), GOPATH=os.path.join(CONSTRUCAO, "gopath"),
               GO111MODULE="off")
    if lang.ident == "c" and "regex" not in teste:
        cmd = [a for a in cmd if a != "-lpcre2-8"]
    r = subprocess.run(cmd, capture_output=True, text=True, env=env)
    if r.returncode != 0:
        return None, "não compilou: " + (r.stderr or r.stdout).strip()[-300:]
    return lang.rodar(destino), None


# ---------------------------------------------------------------- versões da GALO

def git(*args):
    return subprocess.run(["git", "-C", RAIZ, *args], capture_output=True, text=True, check=True).stdout.strip()


def preparar_versao(tag):
    """Monta a GALO de uma tag: devolve (versão, data, implementação, compilar(f, d), rodar(d), env)."""
    pasta = os.path.join(CONSTRUCAO, "versoes", tag)
    if not os.path.isdir(pasta):
        r = subprocess.run(["git", "-C", RAIZ, "archive", tag], capture_output=True)
        if r.returncode != 0:
            raise SystemExit(f"git archive {tag} falhou (a tag existe neste repositório?): {r.stderr.decode(errors='replace').strip()}")
        os.makedirs(pasta)
        subprocess.run(["tar", "-x", "-C", pasta], input=r.stdout, check=True)
    data = git("log", "-1", "--format=%ad", "--date=short", f"{tag}^{{commit}}")
    with open(os.path.join(pasta, "galo", "__init__.py"), encoding="utf-8") as f:
        versao = re.search(r'__version__ = "([^"]+)"', f.read()).group(1)
    cargo_toml = os.path.join(pasta, "rust", "Cargo.toml")
    if os.path.isfile(cargo_toml):
        exe = os.path.join(pasta, "galo-nativo")
        if not os.path.isfile(exe):
            cargo = os.environ.get("CARGO") or shutil.which("cargo")
            if not cargo:
                raise SystemExit(f"cargo não encontrado: é preciso para montar a GALO {versao} (indique em CARGO)")
            print(f"  compilando a GALO {versao} ({tag})...", flush=True)
            # um diretório de compilação para todas as versões: as dependências são reaproveitadas
            alvo = os.path.join(CONSTRUCAO, "cargo-target")
            subprocess.run([cargo, "build", "--release", "--locked", "--manifest-path", cargo_toml, "--target-dir", alvo],
                           check=True, capture_output=True)
            shutil.copy2(os.path.join(alvo, "release", "galo"), exe)
        return (versao, data, "VM nativa (Rust)", lambda f, d: [exe, "compilar", f, "-o", d],
                lambda d: [exe, "rodar", d], None)
    python = os.environ.get("PYTHON") or sys.executable
    env = dict(os.environ, PYTHONPATH=pasta)
    return (versao, data, "VM em Python", lambda f, d: [python, "-m", "galo", "compilar", f, "-o", d],
            lambda d: [python, "-m", "galo", "rodar", d], env)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--linguagens", help="ids separados por vírgula (padrão: todas as encontradas)")
    ap.add_argument("--testes", help="testes separados por vírgula (padrão: todos)")
    ap.add_argument("--repeticoes", type=int, default=5)
    ap.add_argument("--aquecimento", type=int, default=1)
    ap.add_argument("--versoes", default="", help="tags da GALO para a linha do tempo (ex.: v0.2.0,v0.3.0)")
    ap.add_argument("--saida", default=os.path.join(RAIZ, "site", "dados", "benchmarks.json"))
    args = ap.parse_args()

    if hasattr(os, "sched_setaffinity"):
        os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
    galo = os.environ.get("GALO") or os.path.join(RAIZ, "rust", "target", "release", "galo")
    langs = linguagens_disponiveis(galo)
    if args.linguagens:
        quero = args.linguagens.split(",")
        langs = [l for l in langs if l.ident in quero]
    testes = [t for t in TESTES if os.path.isdir(os.path.join(AQUI, t))]
    if args.testes:
        testes = [t for t in testes if t in args.testes.split(",")]

    resultados = {t: {} for t in testes}
    problemas = []
    for lang in langs:
        print(f"{lang.nome} {lang.versao or ''}", flush=True)
        construcao = os.path.join(CONSTRUCAO, lang.ident)
        for t in testes:
            with open(os.path.join(AQUI, t, "saida.txt"), encoding="utf-8") as f:
                esperado = f.read()
            cmd, erro = preparar(lang, t, construcao)
            if cmd is None:
                if erro:
                    problemas.append(f"{lang.ident}/{t}: {erro}")
                    print(f"  {t:12} {erro}", flush=True)
                continue
            r, erro = medir(cmd, esperado, args.aquecimento, args.repeticoes)
            if r is None:
                problemas.append(f"{lang.ident}/{t}: {erro}")
                print(f"  {t:12} {erro}", flush=True)
                continue
            resultados[t][lang.ident] = r
            memoria = f"{r['mem_mib']:7.1f} MiB" if r["mem_mib"] is not None else ""
            print(f"  {t:12} {r['ms']:10.1f} ms  {memoria}", flush=True)

    linha_do_tempo = []
    for tag in [v for v in args.versoes.split(",") if v]:
        versao, data, impl, compilar, rodar, env = preparar_versao(tag)
        print(f"GALO {versao} ({impl})", flush=True)
        construcao = os.path.join(CONSTRUCAO, "versoes", tag + "-galoc")
        os.makedirs(construcao, exist_ok=True)
        tempos = {}
        for t in testes:
            with open(os.path.join(AQUI, t, "saida.txt"), encoding="utf-8") as f:
                esperado = f.read()
            destino = os.path.join(construcao, t + ".galoc")
            r = subprocess.run(compilar(os.path.join(AQUI, t, "programa.galo"), destino), capture_output=True, text=True, env=env)
            if r.returncode != 0:
                print(f"  {t:12} não compilou nesta versão", flush=True)
                continue
            m, erro = medir(rodar(destino), esperado, args.aquecimento, args.repeticoes, env=env, limite_lento=5.0)
            if m is None:
                print(f"  {t:12} {erro}", flush=True)
                continue
            tempos[t] = m
            print(f"  {t:12} {m['ms']:10.1f} ms", flush=True)
        linha_do_tempo.append({"versao": versao, "data": data, "implementacao": impl, "resultados": tempos})
    # a versão atual (a deste repositório) fecha a linha do tempo
    if any("galo" in resultados[t] for t in testes):
        with open(os.path.join(RAIZ, "galo", "__init__.py"), encoding="utf-8") as f:
            atual = re.search(r'__version__ = "([^"]+)"', f.read()).group(1)
        if not any(v["versao"] == atual for v in linha_do_tempo):
            linha_do_tempo.append({"versao": atual, "data": datetime.date.today().isoformat(), "implementacao": "VM nativa (Rust)",
                                   "resultados": {t: resultados[t]["galo"] for t in testes if "galo" in resultados[t]}})

    cpu = platform.processor()
    try:
        with open("/proc/cpuinfo", encoding="utf-8") as f:
            cpu = re.search(r"model name\s*:\s*(.+)", f.read()).group(1).strip()
    except (OSError, AttributeError):
        pass
    dados = {
        "gerado_em": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
        "ambiente": {"sistema": f"{platform.system()} {platform.release()}", "cpu": cpu,
                     "metodo": f"{args.aquecimento} aquecimento(s) e {args.repeticoes} medições por programa (os que levam "
                               "mais de alguns segundos, só uma); mediana do tempo de parede do processo inteiro, com a "
                               "partida; um processador lógico; programas da GALO pré-compilados (.galoc)"},
        "linguagens": [{"id": l.ident, "nome": l.nome, "versao": l.versao} for l in langs],
        "testes": [{"id": t, "nome": TESTES[t][0], "descricao": TESTES[t][1]} for t in testes],
        "resultados": resultados,
        "linha_do_tempo": linha_do_tempo,
        "problemas": problemas,
    }
    os.makedirs(os.path.dirname(args.saida), exist_ok=True)
    with open(args.saida, "w", encoding="utf-8") as f:
        json.dump(dados, f, ensure_ascii=False, indent=1)
        f.write("\n")
    print("Gravado em", os.path.relpath(args.saida, RAIZ))
    if problemas:
        print("Problemas:", *problemas, sep="\n  ")


if __name__ == "__main__":
    main()
