# k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
IM, IA, IC = 139968, 3877, 29573


def gerar_dna(n):
    partes = []
    semente = 42
    for _ in range(n):
        semente = (semente * IA + IC) % IM
        partes.append("ACGT"[semente * 4 // IM])
    return "".join(partes)


def frequencias(dna, k):
    contagem = {}
    for i in range(len(dna) - k + 1):
        trecho = dna[i:i + k]
        contagem[trecho] = contagem.get(trecho, 0) + 1
    return contagem


dna = gerar_dna(200000)
for k in (1, 2):
    contagem = frequencias(dna, k)
    total = len(dna) - k + 1
    for trecho in sorted(contagem, key=lambda t: (-contagem[t], t)):
        print(trecho, contagem[trecho] * 100000 // total)
for trecho in ("GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"):
    print(f"{frequencias(dna, len(trecho)).get(trecho, 0)}\t{trecho}")
