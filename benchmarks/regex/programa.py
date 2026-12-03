# regex: busca e troca com expressões regulares num texto de DNA
import re

IM, IA, IC = 139968, 3877, 29573


def gerar_dna(n):
    partes = []
    semente = 42
    for _ in range(n):
        semente = (semente * IA + IC) % IM
        partes.append("acgt"[semente * 4 // IM])
    return "".join(partes)


dna = gerar_dna(300000)
variantes = [
    "agggtaaa|tttaccct", "[cgt]gggtaaa|tttaccc[acg]", "a[act]ggtaaa|tttacc[agt]t",
    "ag[act]gtaaa|tttac[agt]ct", "agg[act]taaa|ttta[agt]cct", "aggg[acg]aaa|ttt[cgt]ccct",
    "agggt[cgt]aa|tt[acg]accct", "agggta[cgt]a|t[acg]taccct", "agggtaa[cgt]|[acg]ttaccct",
]
for v in variantes:
    print(v, len(re.findall(v, dna)))
for padrao, novo in (("a[cg]t", "<1>"), ("g[at]c", "<22>"), ("tt+a", "-"), ("c(g|t)g", "\\1")):
    dna = re.sub(padrao, novo, dna)
print(len(dna))
