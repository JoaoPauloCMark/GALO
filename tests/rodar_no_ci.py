"""Roda módulos de teste no CI e publica cada falha como anotação do GitHub Actions.

    python rodar_no_ci.py test_nativo [outro_modulo ...]

As anotações (`::error ...::`) aparecem no resumo do workflow e podem ser lidas pela API pública,
sem precisar baixar o log inteiro. Fora do CI, funciona como `python -m unittest -v`.
"""

import sys
import unittest


def _escapar(texto: str) -> str:
    return texto.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def main() -> int:
    # as anotações precisam sair em UTF-8 (no Windows, a saída padrão usaria a página de código do console)
    for fluxo in (sys.stdout, sys.stderr):
        if hasattr(fluxo, "reconfigure"):
            fluxo.reconfigure(encoding="utf-8")
    nomes = sys.argv[1:] or ["test_nativo"]
    suite = unittest.defaultTestLoader.loadTestsFromNames(nomes)
    resultado = unittest.TextTestRunner(verbosity=2).run(suite)
    for teste, detalhe in resultado.failures + resultado.errors:
        # só o fim do rastro, onde está a mensagem (o limite das anotações é generoso, mas não infinito)
        trecho = "\n".join(detalhe.strip().splitlines()[-60:])
        print(f"::error title={_escapar(teste.id())}::{_escapar(trecho)}")
    return 0 if resultado.wasSuccessful() else 1


if __name__ == "__main__":
    sys.exit(main())
