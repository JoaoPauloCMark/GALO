// spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
#include <cmath>
#include <cstdio>
#include <vector>

using Vetor = std::vector<double>;

static double a(int i, int j) {
    return 1.0 / ((i + j) * (i + j + 1) / 2 + i + 1);
}

static Vetor mult_av(const Vetor &v, int n) {
    Vetor saida(n);
    for (int i = 0; i < n; i++) {
        double soma = 0.0;
        for (int j = 0; j < n; j++)
            soma += a(i, j) * v[j];
        saida[i] = soma;
    }
    return saida;
}

static Vetor mult_atv(const Vetor &v, int n) {
    Vetor saida(n);
    for (int i = 0; i < n; i++) {
        double soma = 0.0;
        for (int j = 0; j < n; j++)
            soma += a(j, i) * v[j];
        saida[i] = soma;
    }
    return saida;
}

static Vetor mult_atav(const Vetor &v, int n) {
    return mult_atv(mult_av(v, n), n);
}

int main() {
    const int n = 150;
    Vetor u(n, 1.0);
    Vetor v(n, 0.0);
    for (int k = 0; k < 10; k++) {
        v = mult_atav(u, n);
        u = mult_atav(v, n);
    }
    double vbv = 0.0, vv = 0.0;
    for (int i = 0; i < n; i++)
        vbv += u[i] * v[i];
    for (int i = 0; i < n; i++)
        vv += v[i] * v[i];
    std::printf("%.9f\n", std::sqrt(vbv / vv));
    return 0;
}
