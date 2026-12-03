// fannkuch-redux: permutações e inversões de prefixos (listas e laços)
#include <stdio.h>
#include <stdlib.h>

static void fannkuch(int n, long *soma_saida, int *max_saida) {
    int *perm1 = malloc((size_t)n * sizeof *perm1);
    int *perm = malloc((size_t)n * sizeof *perm);
    int *contagem = malloc((size_t)n * sizeof *contagem);
    if (!perm1 || !perm || !contagem) {
        perror("malloc");
        exit(1);
    }
    for (int i = 0; i < n; i++) {
        perm1[i] = i;
        perm[i] = 0;
        contagem[i] = 0;
    }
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
                int t = perm[i];
                perm[i] = perm[j];
                perm[j] = t;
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
            if (r == n) {
                free(perm1);
                free(perm);
                free(contagem);
                *soma_saida = soma;
                *max_saida = max_viradas;
                return;
            }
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

int main(void) {
    const int n = 9;
    long soma;
    int max_viradas;
    fannkuch(n, &soma, &max_viradas);
    printf("%ld\n", soma);
    printf("Pfannkuchen(%d) = %d\n", n, max_viradas);
    return 0;
}
