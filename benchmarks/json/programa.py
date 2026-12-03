# json: gera, escreve e lê de volta um documento JSON
import json


def montar(n):
    itens = []
    for i in range(n):
        itens.append({"id": i, "nome": "item " + str(i), "preco": i * 1.5 + 0.25,
                      "tags": ["a", "b", str(i % 7)], "ativo": i % 3 == 0})
    return {"itens": itens, "total": n}


def somar(dados):
    soma_ids = 0
    ativos = 0
    soma_precos = 0.0
    letras = 0
    for item in dados["itens"]:
        soma_ids += item["id"]
        if item["ativo"]:
            ativos += 1
        soma_precos += item["preco"]
        letras += len(item["nome"]) + len(item["tags"])
    print(soma_ids, ativos, f"{soma_precos:.2f}", letras, dados["total"])


texto = json.dumps(montar(20000))
somar(json.loads(texto))
