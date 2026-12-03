// regex: busca e troca com expressões regulares num texto de DNA
#define PCRE2_CODE_UNIT_WIDTH 8
#include <pcre2.h>
#include <stdio.h>
#include <stdlib.h>

#define IM 139968
#define IA 3877
#define IC 29573

static char *gerar_dna(size_t n) {
    char *dna = malloc(n + 1);
    if (!dna) {
        perror("malloc");
        exit(1);
    }
    long semente = 42;
    for (size_t i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        dna[i] = "acgt"[semente * 4 / IM];
    }
    dna[n] = '\0';
    return dna;
}

static pcre2_code *compilar(const char *padrao) {
    int erro;
    PCRE2_SIZE posicao;
    pcre2_code *re = pcre2_compile((PCRE2_SPTR)padrao, PCRE2_ZERO_TERMINATED, 0, &erro,
                                   &posicao, NULL);
    if (!re) {
        PCRE2_UCHAR mensagem[256];
        pcre2_get_error_message(erro, mensagem, sizeof mensagem);
        fprintf(stderr, "padrão %s inválido: %s\n", padrao, (const char *)mensagem);
        exit(1);
    }
    return re;
}

// Quantos casamentos sem sobreposição existem no texto (como len(re.findall(...))).
static long contar(const char *padrao, const char *texto, size_t tam) {
    pcre2_code *re = compilar(padrao);
    pcre2_match_data *dados = pcre2_match_data_create_from_pattern(re, NULL);
    long quantos = 0;
    PCRE2_SIZE inicio = 0;
    while (inicio <= tam) {
        int rc = pcre2_match(re, (PCRE2_SPTR)texto, tam, inicio, 0, dados, NULL);
        if (rc == PCRE2_ERROR_NOMATCH)
            break;
        if (rc < 0) {
            fprintf(stderr, "erro %d ao buscar %s\n", rc, padrao);
            exit(1);
        }
        const PCRE2_SIZE *ov = pcre2_get_ovector_pointer(dados);
        quantos++;
        inicio = ov[1] > ov[0] ? ov[1] : ov[1] + 1;
    }
    pcre2_match_data_free(dados);
    pcre2_code_free(re);
    return quantos;
}

// Troca todos os casamentos (como re.sub); devolve um texto novo e libera o antigo.
static char *substituir(const char *padrao, const char *novo, char *texto, size_t *tam) {
    pcre2_code *re = compilar(padrao);
    PCRE2_SIZE capacidade = *tam + *tam / 2 + 1;
    PCRE2_UCHAR *saida = malloc(capacidade);
    PCRE2_SIZE tam_saida = capacidade;
    uint32_t opcoes = PCRE2_SUBSTITUTE_GLOBAL | PCRE2_SUBSTITUTE_OVERFLOW_LENGTH;
    int rc = saida ? pcre2_substitute(re, (PCRE2_SPTR)texto, *tam, 0, opcoes, NULL, NULL,
                                      (PCRE2_SPTR)novo, PCRE2_ZERO_TERMINATED, saida,
                                      &tam_saida)
                   : PCRE2_ERROR_NOMEMORY;
    if (rc == PCRE2_ERROR_NOMEMORY && saida) { // saída não coube: tam_saida diz quanto falta
        capacidade = tam_saida;
        PCRE2_UCHAR *maior = realloc(saida, capacidade);
        if (maior) {
            saida = maior;
            rc = pcre2_substitute(re, (PCRE2_SPTR)texto, *tam, 0, opcoes, NULL, NULL,
                                  (PCRE2_SPTR)novo, PCRE2_ZERO_TERMINATED, saida, &tam_saida);
        }
    }
    if (rc < 0) {
        fprintf(stderr, "erro %d ao trocar %s\n", rc, padrao);
        exit(1);
    }
    pcre2_code_free(re);
    free(texto);
    *tam = tam_saida;
    return (char *)saida;
}

int main(void) {
    size_t tam = 300000;
    char *dna = gerar_dna(tam);
    const char *variantes[] = {
        "agggtaaa|tttaccct",         "[cgt]gggtaaa|tttaccc[acg]", "a[act]ggtaaa|tttacc[agt]t",
        "ag[act]gtaaa|tttac[agt]ct", "agg[act]taaa|ttta[agt]cct", "aggg[acg]aaa|ttt[cgt]ccct",
        "agggt[cgt]aa|tt[acg]accct", "agggta[cgt]a|t[acg]taccct", "agggtaa[cgt]|[acg]ttaccct",
    };
    for (size_t i = 0; i < sizeof variantes / sizeof variantes[0]; i++)
        printf("%s %ld\n", variantes[i], contar(variantes[i], dna, tam));

    // "$1" é a referência ao grupo 1 no PCRE2 (o "\1" do Python)
    const char *trocas[][2] = {{"a[cg]t", "<1>"}, {"g[at]c", "<22>"}, {"tt+a", "-"}, {"c(g|t)g", "$1"}};
    for (size_t i = 0; i < sizeof trocas / sizeof trocas[0]; i++)
        dna = substituir(trocas[i][0], trocas[i][1], dna, &tam);
    printf("%zu\n", tam);
    free(dna);
    return 0;
}
