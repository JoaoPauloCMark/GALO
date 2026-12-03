// crivo de Eratóstenes: quantos primos até N (lista de booleanos)
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>

static long crivo(long n) {
    bool *primo = malloc((size_t)(n + 1) * sizeof *primo);
    if (!primo) {
        perror("malloc");
        exit(1);
    }
    for (long i = 0; i <= n; i++)
        primo[i] = true;
    long quantos = 0;
    for (long i = 2; i <= n; i++) {
        if (primo[i]) {
            quantos++;
            for (long k = i * i; k <= n; k += i)
                primo[k] = false;
        }
    }
    free(primo);
    return quantos;
}

int main(void) {
    printf("%ld\n", crivo(2000000));
    return 0;
}
