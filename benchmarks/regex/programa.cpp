// regex: busca e troca com expressões regulares num texto de DNA
#include <cstddef>
#include <iostream>
#include <iterator>
#include <regex>
#include <string>
#include <utility>

constexpr long IM = 139968, IA = 3877, IC = 29573;

static std::string gerar_dna(std::size_t n) {
    std::string dna;
    dna.reserve(n);
    long semente = 42;
    for (std::size_t i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        dna += "acgt"[semente * 4 / IM];
    }
    return dna;
}

int main() {
    std::string dna = gerar_dna(300000);
    const char *variantes[] = {
        "agggtaaa|tttaccct",         "[cgt]gggtaaa|tttaccc[acg]", "a[act]ggtaaa|tttacc[agt]t",
        "ag[act]gtaaa|tttac[agt]ct", "agg[act]taaa|ttta[agt]cct", "aggg[acg]aaa|ttt[cgt]ccct",
        "agggt[cgt]aa|tt[acg]accct", "agggta[cgt]a|t[acg]taccct", "agggtaa[cgt]|[acg]ttaccct",
    };
    for (const char *v : variantes) {
        std::regex re(v);
        auto quantos = std::distance(std::sregex_iterator(dna.begin(), dna.end(), re),
                                     std::sregex_iterator());
        std::cout << v << ' ' << quantos << '\n';
    }
    // "$1" é a referência ao grupo 1 no std::regex (o "\1" do Python)
    const std::pair<const char *, const char *> trocas[] = {
        {"a[cg]t", "<1>"}, {"g[at]c", "<22>"}, {"tt+a", "-"}, {"c(g|t)g", "$1"}};
    for (const auto &[padrao, novo] : trocas)
        dna = std::regex_replace(dna, std::regex(padrao), novo);
    std::cout << dna.size() << '\n';
    return 0;
}
