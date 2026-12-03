/* Medidor usado por rodar.py: roda um programa e informa o tempo e o pico de memória dele.
 *
 *     medir ARQUIVO_DA_SAIDA PROGRAMA [ARGUMENTOS...]
 *
 * Escreve na saída padrão "NANOSSEGUNDOS PICO_RSS_KIB CODIGO_DE_SAIDA". É um processo pequeno: o
 * pico de memória que o sistema informa para o filho não inclui a memória de quem mede (medindo
 * direto do Python, o filho herdaria ~18 MiB do interpretador antes do exec). */
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 3) {
        fprintf(stderr, "uso: medir ARQUIVO_DA_SAIDA PROGRAMA [ARGUMENTOS...]\n");
        return 2;
    }
    int saida = open(argv[1], O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    int nulo = open("/dev/null", O_WRONLY | O_CLOEXEC);
    if (saida < 0 || nulo < 0) {
        perror("medir");
        return 2;
    }
    struct timespec inicio, fim;
    clock_gettime(CLOCK_MONOTONIC, &inicio);
    pid_t pid = fork();
    if (pid == 0) {
        dup2(saida, 1);
        dup2(nulo, 2);
        execvp(argv[2], argv + 2);
        _exit(127);
    }
    int status;
    struct rusage uso;
    if (pid < 0 || wait4(pid, &status, 0, &uso) < 0) {
        perror("medir");
        return 2;
    }
    clock_gettime(CLOCK_MONOTONIC, &fim);
    long long ns = (long long)(fim.tv_sec - inicio.tv_sec) * 1000000000LL + (fim.tv_nsec - inicio.tv_nsec);
    int codigo = WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
    printf("%lld %ld %d\n", ns, uso.ru_maxrss, codigo);
    return 0;
}
