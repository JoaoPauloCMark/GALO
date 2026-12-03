// binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
#include <stdio.h>
#include <stdlib.h>

typedef struct No {
    struct No *esq, *dir;
} No;

static No *criar(int p) {
    No *no = malloc(sizeof *no);
    if (!no) {
        perror("malloc");
        exit(1);
    }
    if (p == 0) {
        no->esq = NULL;
        no->dir = NULL;
    } else {
        no->esq = criar(p - 1);
        no->dir = criar(p - 1);
    }
    return no;
}

static long conferir(const No *a) {
    if (a->esq == NULL)
        return 1;
    return 1 + conferir(a->esq) + conferir(a->dir);
}

static void liberar(No *a) {
    if (a->esq != NULL) {
        liberar(a->esq);
        liberar(a->dir);
    }
    free(a);
}

int main(void) {
    int n = 14;
    int minima = 4;
    int maxima = minima + 2 > n ? minima + 2 : n;

    No *esticada = criar(maxima + 1);
    printf("esticada de profundidade %d: %ld\n", maxima + 1, conferir(esticada));
    liberar(esticada);

    No *longa = criar(maxima);
    for (int p = minima; p <= maxima; p += 2) {
        long vezes = 1L << (maxima - p + minima);
        long total = 0;
        for (long i = 0; i < vezes; i++) {
            No *a = criar(p);
            total += conferir(a);
            liberar(a);
        }
        printf("%ld árvores de profundidade %d: %ld\n", vezes, p, total);
    }
    printf("longa de profundidade %d: %ld\n", maxima, conferir(longa));
    liberar(longa);
    return 0;
}
