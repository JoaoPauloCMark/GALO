"""Funções auxiliares compartilhadas pelos testes."""

from __future__ import annotations

import io
import os
import subprocess
import sys

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if RAIZ not in sys.path:
    sys.path.insert(0, RAIZ)

from galo.compiler import compile_source  # noqa: E402
from galo.errors import CompilationError, GaloRuntimeError  # noqa: E402
from galo.runtime.vm import VM  # noqa: E402

EXEMPLOS = os.path.join(RAIZ, "examples")
ESPERADO = os.path.join(RAIZ, "tests", "esperado")


# Implementação testada: "python" (referência) ou "rust" (galo nativo, em rust/).
IMPL = os.environ.get("GALO_IMPL", "python")
GALO_RUST = os.environ.get("GALO_RUST") or os.path.join(
    RAIZ, "rust", "target", "release", "galo.exe" if os.name == "nt" else "galo")


def _rust_fonte(fonte: str, entradas=None, args=(), max_frames=None, so_compilar=False) -> dict:
    """Compila e executa `fonte` com o galo nativo (rust/), devolvendo o resultado em JSON."""
    import json
    import tempfile

    from galo.errors import GaloInternalError

    with tempfile.TemporaryDirectory() as pasta:
        arq = os.path.join(pasta, "fonte.galo")
        with open(arq, "w", encoding="utf-8", newline="") as f:
            f.write(fonte)
        cmd = [GALO_RUST, "__teste-fonte", arq, "--nome", "teste.galo"]
        if so_compilar:
            cmd.append("--so-compilar")
        if entradas is not None:
            ent = os.path.join(pasta, "entradas")
            with open(ent, "w", encoding="utf-8", newline="") as f:
                f.write("\x1e".join(entradas))
            cmd += ["--entradas", ent]
        if max_frames is not None:
            cmd += ["--limite-pilha", str(max_frames)]
        cmd += ["--", *[str(a) for a in args]]
        r = subprocess.run(cmd, capture_output=True, timeout=300)
    if r.returncode != 0 or not r.stdout:
        raise GaloInternalError(f"galo nativo falhou ({r.returncode}): {r.stderr.decode('utf-8', 'replace')}")
    return json.loads(r.stdout.decode("utf-8"))


def _erro_de_json(e: dict, classe=None):
    from galo.errors import (GaloBytecodeError, GaloFileError, GaloLexError, GaloSemanticError, GaloSyntaxError,
                             GaloWarning)
    tipos = {"erro léxico": GaloLexError, "erro sintático": GaloSyntaxError, "erro semântico": GaloSemanticError,
             "erro de execução": GaloRuntimeError, "erro de bytecode": GaloBytecodeError,
             "erro de arquivo": GaloFileError, "aviso": GaloWarning}
    cls = classe or tipos.get(e["tipo"], GaloRuntimeError)
    err = cls(e["code"], e["message"], e["line"], e["col"], e.get("length", 1), e["suggestion"], e["file"])
    err.trace = [tuple(t) for t in e.get("trace", [])]
    err.incomplete = e.get("incomplete", False)
    return err


def _compilacao_rust(fonte: str) -> dict:
    dados = _rust_fonte(fonte, so_compilar=True)
    if not dados["compilou"]:
        erros = [_erro_de_json(e) for e in dados["erros"]]
        avisos = [_erro_de_json(e) for e in dados["avisos"]]
        raise CompilationError(erros, avisos)
    return dados


def _executar_rust(fonte: str, entradas, args, max_frames) -> str:
    from galo.errors import GaloExit, GaloInternalError

    dados = _rust_fonte(fonte, entradas, args, max_frames)
    if not dados["compilou"]:
        raise CompilationError([_erro_de_json(e) for e in dados["erros"]], [_erro_de_json(e) for e in dados["avisos"]])
    if dados["interna"]:
        raise GaloInternalError(dados["interna"])
    if dados["sair"] is not None:
        raise GaloExit(dados["sair"])
    if dados["erro"]:
        err = _erro_de_json(dados["erro"], GaloRuntimeError)
        err.saida_parcial = dados["saida"]
        raise err
    return dados["saida"]


def executar(fonte: str, entradas=None, args=(), max_frames: int | None = None) -> str:
    """Compila e executa `fonte`, devolvendo tudo o que foi mostrado."""
    if IMPL == "rust":
        return _executar_rust(fonte, entradas, args, max_frames)
    out = io.StringIO()
    linhas = list(entradas or [])

    def ler(prompt=""):
        out.write(prompt)
        if not linhas:
            raise EOFError
        return linhas.pop(0)

    resultado = compile_source(fonte, "teste.galo")
    kwargs = {} if max_frames is None else {"max_frames": max_frames}
    VM(out=out, input_fn=ler, args=args, **kwargs).run(resultado.module)
    return out.getvalue()


def erros_de_compilacao(fonte: str) -> list:
    if IMPL == "rust":
        try:
            _compilacao_rust(fonte)
        except CompilationError as exc:
            return exc.errors
        return []
    try:
        compile_source(fonte, "teste.galo")
    except CompilationError as exc:
        return exc.errors
    return []


def codigos(fonte: str) -> list[str]:
    return [e.code for e in erros_de_compilacao(fonte)]


def avisos(fonte: str) -> list[str]:
    if IMPL == "rust":
        try:
            dados = _compilacao_rust(fonte)
        except CompilationError as exc:
            return [w.code for w in exc.warnings]
        return [w["code"] for w in dados["avisos"]]
    try:
        return [w.code for w in compile_source(fonte, "teste.galo").warnings]
    except CompilationError as exc:
        return [w.code for w in exc.warnings]


def erro_de_execucao(fonte: str, **kw) -> GaloRuntimeError:
    try:
        executar(fonte, **kw)
    except GaloRuntimeError as exc:
        return exc
    raise AssertionError("era esperado um erro de execução")


def comando_galo() -> list[str]:
    """Como chamar o comando `galo` da implementação testada."""
    return [GALO_RUST] if IMPL == "rust" else [sys.executable, "-m", "galo"]


def galo_cli(*args, entrada: str | None = None, cwd: str | None = None, timeout: int = 60):
    """Executa `python -m galo ...` em um processo separado."""
    env = dict(os.environ)
    env["PYTHONPATH"] = RAIZ + os.pathsep + env.get("PYTHONPATH", "")
    env["GALO_SEM_COR"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    comando = [GALO_RUST] if IMPL == "rust" else [sys.executable, "-m", "galo"]
    return subprocess.run(
        [*comando, *args],
        input=entrada, capture_output=True, text=True, encoding="utf-8",
        cwd=cwd or RAIZ, env=env, timeout=timeout,
    )


def ler_exemplo(nome: str) -> str:
    with open(os.path.join(EXEMPLOS, nome), encoding="utf-8") as f:
        return f.read()
