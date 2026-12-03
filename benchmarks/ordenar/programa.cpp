// ordenar: ordena uma lista grande de inteiros
#include <algorithm>
#include <cstddef>
#include <iostream>
#include <vector>

constexpr long long IM = 139968, IA = 3877, IC = 29573;

static std::vector<long long> gerar(std::size_t n) {
    std::vector<long long> numeros;
    numeros.reserve(n);
    long long semente = 42;
    for (std::size_t i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        long long alto = semente;
        semente = (semente * IA + IC) % IM;
        numeros.push_back(alto * IM + semente);
    }
    return numeros;
}

int main() {
    const std::size_t n = 400000;
    std::vector<long long> ordenados = gerar(n);
    std::sort(ordenados.begin(), ordenados.end());
    long long soma = 0;
    for (std::size_t i = 0; i < n; i += 1000)
        soma = (soma + ordenados[i] * static_cast<long long>(i / 1000 + 1)) % 1000000007;
    std::cout << ordenados[0] << ' ' << ordenados[n / 2] << ' ' << ordenados[n - 1] << ' '
              << soma << '\n';
    return 0;
}
