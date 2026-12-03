// k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
#include <algorithm>
#include <cstddef>
#include <iostream>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

constexpr long IM = 139968, IA = 3877, IC = 29573;

static std::string gerar_dna(std::size_t n) {
    std::string dna;
    dna.reserve(n);
    long semente = 42;
    for (std::size_t i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        dna += "ACGT"[semente * 4 / IM];
    }
    return dna;
}

static std::unordered_map<std::string, int> frequencias(const std::string &dna, std::size_t k) {
    std::unordered_map<std::string, int> contagem;
    for (std::size_t i = 0; i + k <= dna.size(); i++)
        ++contagem[dna.substr(i, k)];
    return contagem;
}

int main() {
    const std::string dna = gerar_dna(200000);
    for (std::size_t k = 1; k <= 2; k++) {
        auto contagem = frequencias(dna, k);
        const long long total = static_cast<long long>(dna.size() - k + 1);
        std::vector<std::pair<std::string, int>> ordem(contagem.begin(), contagem.end());
        std::sort(ordem.begin(), ordem.end(), [](const auto &a, const auto &b) {
            if (a.second != b.second)
                return a.second > b.second;
            return a.first < b.first;
        });
        for (const auto &[trecho, vezes] : ordem)
            std::cout << trecho << ' ' << static_cast<long long>(vezes) * 100000 / total << '\n';
    }
    for (const std::string trecho : {"GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"}) {
        auto contagem = frequencias(dna, trecho.size());
        auto it = contagem.find(trecho);
        std::cout << (it != contagem.end() ? it->second : 0) << '\t' << trecho << '\n';
    }
    return 0;
}
