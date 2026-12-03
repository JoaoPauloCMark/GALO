// spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

static double a(int i, int j) {
    return 1.0 / ((i + j) * (i + j + 1) / 2 + i + 1);
}

static void mult_av(const double *v, double *saida, int n) {
    for (int i = 0; i < n; i++) {
        double soma = 0.0;
        for (int j = 0; j < n; j++)
            soma += a(i, j) * v[j];
        saida[i] = soma;
    }
}

static void mult_atv(const double *v, double *saida, int n) {
    for (int i = 0; i < n; i++) {
        double soma = 0.0;
        for (int j = 0; j < n; j++)
            soma += a(j, i) * v[j];
        saida[i] = soma;
    }
}

static void mult_atav(const double *v, double *saida, double *tmp, int n) {
    mult_av(v, tmp, n);
    mult_atv(tmp, saida, n);
}

int main(void) {
    const int n = 150;
    double *u = malloc((size_t)n * sizeof *u);
    double *v = malloc((size_t)n * sizeof *v);
    double *tmp = malloc((size_t)n * sizeof *tmp);
    if (!u || !v || !tmp) {
        perror("malloc");
        return 1;
    }
    for (int i = 0; i < n; i++) {
        u[i] = 1.0;
        v[i] = 0.0;
    }
    for (int k = 0; k < 10; k++) {
        mult_atav(u, v, tmp, n);
        mult_atav(v, u, tmp, n);
    }
    double vbv = 0.0, vv = 0.0;
    for (int i = 0; i < n; i++)
        vbv += u[i] * v[i];
    for (int i = 0; i < n; i++)
        vv += v[i] * v[i];
    printf("%.9f\n", sqrt(vbv / vv));
    free(u);
    free(v);
    free(tmp);
    return 0;
}
