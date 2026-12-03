# binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
def criar(p):
    if p == 0:
        return (None, None)
    return (criar(p - 1), criar(p - 1))


def conferir(a):
    esq, dir = a
    if esq is None:
        return 1
    return 1 + conferir(esq) + conferir(dir)


def main(n):
    mínima = 4
    máxima = max(mínima + 2, n)
    print(f"esticada de profundidade {máxima + 1}: {conferir(criar(máxima + 1))}")
    longa = criar(máxima)
    for p in range(mínima, máxima + 1, 2):
        vezes = 2 ** (máxima - p + mínima)
        total = 0
        for _ in range(vezes):
            total += conferir(criar(p))
        print(f"{vezes} árvores de profundidade {p}: {total}")
    print(f"longa de profundidade {máxima}: {conferir(longa)}")


main(14)
