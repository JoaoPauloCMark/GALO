// crivo de Eratóstenes: quantos primos até N (lista de booleanos)
#include <iostream>
#include <vector>

static long crivo(long n) {
    std::vector<bool> primo(n + 1, true);
    long quantos = 0;
    for (long i = 2; i <= n; i++) {
        if (primo[i]) {
            quantos++;
            for (long k = i * i; k <= n; k += i)
                primo[k] = false;
        }
    }
    return quantos;
}

int main() {
    std::cout << crivo(2000000) << '\n';
    return 0;
}
