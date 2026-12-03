// k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define IM 139968
#define IA 3877
#define IC 29573

// Tabela hash de texto -> contagem, com endereçamento aberto (sondagem linear).
typedef struct {
    char *chave; // NULL marca posição vazia
    size_t tam;
    uint64_t hash;
    long valor;
} Entrada;

typedef struct {
    Entrada *entradas;
    size_t capacidade; // sempre potência de 2
    size_t quantidade;
} Tabela;

static void *alocar(size_t tam) {
    void *p = malloc(tam);
    if (!p) {
        perror("malloc");
        exit(1);
    }
    return p;
}

static uint64_t hash_texto(const char *s, size_t tam) { // FNV-1a
    uint64_t h = 14695981039346656037ULL;
    for (size_t i = 0; i < tam; i++) {
        h ^= (unsigned char)s[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static void tabela_iniciar(Tabela *t) {
    t->capacidade = 16;
    t->quantidade = 0;
    t->entradas = calloc(t->capacidade, sizeof *t->entradas);
    if (!t->entradas) {
        perror("calloc");
        exit(1);
    }
}

static Entrada *tabela_procurar(const Tabela *t, const char *chave, size_t tam, uint64_t h) {
    size_t mascara = t->capacidade - 1;
    for (size_t i = h & mascara;; i = (i + 1) & mascara) {
        Entrada *e = &t->entradas[i];
        if (e->chave == NULL ||
            (e->hash == h && e->tam == tam && memcmp(e->chave, chave, tam) == 0))
            return e;
    }
}

static void tabela_crescer(Tabela *t) {
    Entrada *antigas = t->entradas;
    size_t capacidade_antiga = t->capacidade;
    t->capacidade *= 2;
    t->entradas = calloc(t->capacidade, sizeof *t->entradas);
    if (!t->entradas) {
        perror("calloc");
        exit(1);
    }
    size_t mascara = t->capacidade - 1;
    for (size_t i = 0; i < capacidade_antiga; i++) {
        if (antigas[i].chave == NULL)
            continue;
        size_t j = antigas[i].hash & mascara;
        while (t->entradas[j].chave != NULL)
            j = (j + 1) & mascara;
        t->entradas[j] = antigas[i];
    }
    free(antigas);
}

static void tabela_somar(Tabela *t, const char *chave, size_t tam, long delta) {
    uint64_t h = hash_texto(chave, tam);
    Entrada *e = tabela_procurar(t, chave, tam, h);
    if (e->chave == NULL) {
        if (2 * (t->quantidade + 1) > t->capacidade) { // carga máxima de 50%
            tabela_crescer(t);
            e = tabela_procurar(t, chave, tam, h);
        }
        e->chave = alocar(tam + 1);
        memcpy(e->chave, chave, tam);
        e->chave[tam] = '\0';
        e->tam = tam;
        e->hash = h;
        e->valor = 0;
        t->quantidade++;
    }
    e->valor += delta;
}

static void tabela_liberar(Tabela *t) {
    for (size_t i = 0; i < t->capacidade; i++)
        free(t->entradas[i].chave);
    free(t->entradas);
}

static char *gerar_dna(size_t n) {
    char *dna = alocar(n + 1);
    long semente = 42;
    for (size_t i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        dna[i] = "ACGT"[semente * 4 / IM];
    }
    dna[n] = '\0';
    return dna;
}

static void frequencias(const char *dna, size_t tam, size_t k, Tabela *contagem) {
    tabela_iniciar(contagem);
    for (size_t i = 0; i + k <= tam; i++)
        tabela_somar(contagem, dna + i, k, 1);
}

static long tabela_obter(const Tabela *t, const char *chave, long padrao) {
    size_t tam = strlen(chave);
    const Entrada *e = tabela_procurar(t, chave, tam, hash_texto(chave, tam));
    return e->chave != NULL ? e->valor : padrao;
}

static int comparar(const void *pa, const void *pb) {
    const Entrada *a = *(const Entrada *const *)pa;
    const Entrada *b = *(const Entrada *const *)pb;
    if (a->valor != b->valor)
        return a->valor > b->valor ? -1 : 1;
    return strcmp(a->chave, b->chave);
}

int main(void) {
    const size_t n = 200000;
    char *dna = gerar_dna(n);

    for (size_t k = 1; k <= 2; k++) {
        Tabela contagem;
        frequencias(dna, n, k, &contagem);
        long long total = (long long)(n - k + 1);
        Entrada **ordem = alocar(contagem.quantidade * sizeof *ordem);
        size_t q = 0;
        for (size_t i = 0; i < contagem.capacidade; i++)
            if (contagem.entradas[i].chave != NULL)
                ordem[q++] = &contagem.entradas[i];
        qsort(ordem, contagem.quantidade, sizeof *ordem, comparar);
        for (size_t i = 0; i < contagem.quantidade; i++)
            printf("%s %lld\n", ordem[i]->chave, (long long)ordem[i]->valor * 100000 / total);
        free(ordem);
        tabela_liberar(&contagem);
    }

    const char *trechos[] = {"GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"};
    for (size_t i = 0; i < sizeof trechos / sizeof trechos[0]; i++) {
        Tabela contagem;
        frequencias(dna, n, strlen(trechos[i]), &contagem);
        printf("%ld\t%s\n", tabela_obter(&contagem, trechos[i], 0), trechos[i]);
        tabela_liberar(&contagem);
    }

    free(dna);
    return 0;
}
