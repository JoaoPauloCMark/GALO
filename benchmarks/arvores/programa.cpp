// binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
#include <algorithm>
#include <iostream>
#include <memory>

struct No {
    std::unique_ptr<No> esq, dir;
};

static std::unique_ptr<No> criar(int p) {
    auto no = std::make_unique<No>();
    if (p > 0) {
        no->esq = criar(p - 1);
        no->dir = criar(p - 1);
    }
    return no;
}

static long conferir(const No &a) {
    if (!a.esq)
        return 1;
    return 1 + conferir(*a.esq) + conferir(*a.dir);
}

int main() {
    const int n = 14;
    const int minima = 4;
    const int maxima = std::max(minima + 2, n);

    std::cout << "esticada de profundidade " << maxima + 1 << ": "
              << conferir(*criar(maxima + 1)) << '\n';
    auto longa = criar(maxima);
    for (int p = minima; p <= maxima; p += 2) {
        long vezes = 1L << (maxima - p + minima);
        long total = 0;
        for (long i = 0; i < vezes; i++)
            total += conferir(*criar(p));
        std::cout << vezes << " árvores de profundidade " << p << ": " << total << '\n';
    }
    std::cout << "longa de profundidade " << maxima << ": " << conferir(*longa) << '\n';
    return 0;
}
