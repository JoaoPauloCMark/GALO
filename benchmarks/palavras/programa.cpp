// palavras: conta palavras de um texto (dividir texto e mapa de contagem)
#include <algorithm>
#include <cstddef>
#include <iostream>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

constexpr long IM = 139968, IA = 3877, IC = 29573;

static std::string gerar_texto(int n) {
    std::string texto;
    long semente = 42;
    for (int i = 0; i < n; i++) {
        semente = (semente * IA + IC) % IM;
        if (i > 0)
            texto += ' ';
        texto += 'p';
        texto += std::to_string(semente % 2000);
    }
    return texto;
}

static std::unordered_map<std::string, int> contar_palavras(const std::string &texto) {
    std::unordered_map<std::string, int> contagem;
    std::size_t inicio = 0;
    for (;;) {
        std::size_t espaco = texto.find(' ', inicio);
        if (espaco == std::string::npos) {
            ++contagem[texto.substr(inicio)];
            break;
        }
        ++contagem[texto.substr(inicio, espaco - inicio)];
        inicio = espaco + 1;
    }
    return contagem;
}

int main() {
    auto contagem = contar_palavras(gerar_texto(300000));
    std::vector<std::pair<std::string, int>> ordem(contagem.begin(), contagem.end());
    std::sort(ordem.begin(), ordem.end(), [](const auto &a, const auto &b) {
        if (a.second != b.second)
            return a.second > b.second;
        return a.first < b.first;
    });
    for (std::size_t i = 0; i < 5 && i < ordem.size(); i++)
        std::cout << ordem[i].first << ' ' << ordem[i].second << '\n';
    std::cout << contagem.size() << '\n';
    return 0;
}
