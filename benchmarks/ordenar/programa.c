// ordenar: ordena uma lista grande de inteiros
#include <stdio.h>
#include <stdlib.h>

#define IM 139968
#define IA 3877
#define IC 29573

static long long *gerar(size_t n) {
    long long *numeros = malloc(n * sizeof *numeros);
    if (!numeros) {
        perror("malloc");
        exit(1);
    }
    long long semente = 42;
    for (size_t i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        long long alto = semente;
        semente = (semente * IA + IC) % IM;
        numeros[i] = alto * IM + semente;
    }
    return numeros;
}

static int comparar(const void *pa, const void *pb) {
    long long a = *(const long long *)pa;
    long long b = *(const long long *)pb;
    return (a > b) - (a < b);
}

int main(void) {
    const size_t n = 400000;
    long long *ordenados = gerar(n);
    qsort(ordenados, n, sizeof *ordenados, comparar);
    long long soma = 0;
    for (size_t i = 0; i < n; i += 1000)
        soma = (soma + ordenados[i] * (long long)(i / 1000 + 1)) % 1000000007;
    printf("%lld %lld %lld %lld\n", ordenados[0], ordenados[n / 2], ordenados[n - 1], soma);
    free(ordenados);
    return 0;
}
