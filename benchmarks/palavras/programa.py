# palavras: conta palavras de um texto (dividir texto e mapa de contagem)
IM, IA, IC = 139968, 3877, 29573


def gerar_texto(n):
    partes = []
    semente = 42
    for _ in range(n):
        semente = (semente * IA + IC) % IM
        partes.append("p" + str(semente % 2000))
    return " ".join(partes)


def contar_palavras(texto):
    contagem = {}
    for palavra in texto.split(" "):
        contagem[palavra] = contagem.get(palavra, 0) + 1
    return contagem


contagem = contar_palavras(gerar_texto(300000))
ordem = sorted(contagem, key=lambda p: (-contagem[p], p))
for palavra in ordem[:5]:
    print(palavra, contagem[palavra])
print(len(contagem))
