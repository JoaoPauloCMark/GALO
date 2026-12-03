// fannkuch-redux: permutações e inversões de prefixos (listas e laços)
#include <iostream>
#include <utility>
#include <vector>

static std::pair<long, int> fannkuch(int n) {
    std::vector<int> perm1(n), perm(n, 0), contagem(n, 0);
    for (int i = 0; i < n; i++)
        perm1[i] = i;
    int max_viradas = 0;
    long soma = 0;
    long num_perm = 0;
    int r = n;
    for (;;) {
        while (r != 1) {
            contagem[r - 1] = r;
            r--;
        }
        for (int i = 0; i < n; i++)
            perm[i] = perm1[i];
        int viradas = 0;
        int k = perm[0];
        while (k != 0) {
            int i = 0, j = k;
            while (i < j) {
                std::swap(perm[i], perm[j]);
                i++;
                j--;
            }
            viradas++;
            k = perm[0];
        }
        if (viradas > max_viradas)
            max_viradas = viradas;
        soma += num_perm % 2 == 0 ? viradas : -viradas;
        for (;;) {
            if (r == n)
                return {soma, max_viradas};
            int primeiro = perm1[0];
            for (int i = 0; i < r; i++)
                perm1[i] = perm1[i + 1];
            perm1[r] = primeiro;
            contagem[r]--;
            if (contagem[r] > 0)
                break;
            r++;
        }
        num_perm++;
    }
}

int main() {
    const int n = 9;
    auto [soma, max_viradas] = fannkuch(n);
    std::cout << soma << '\n';
    std::cout << "Pfannkuchen(" << n << ") = " << max_viradas << '\n';
    return 0;
}
