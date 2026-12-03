# ordenar: ordena uma lista grande de inteiros
IM, IA, IC = 139968, 3877, 29573


def gerar(n):
    numeros = []
    semente = 42
    for _ in range(n):
        semente = (semente * IA + IC) % IM
        alto = semente
        semente = (semente * IA + IC) % IM
        numeros.append(alto * IM + semente)
    return numeros


n = 400000
ordenados = sorted(gerar(n))
soma = 0
for i in range(0, n, 1000):
    soma = (soma + ordenados[i] * (i // 1000 + 1)) % 1000000007
print(ordenados[0], ordenados[n // 2], ordenados[n - 1], soma)
