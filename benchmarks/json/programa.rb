# json: gera, escreve e lê de volta um documento JSON
require "json"

def montar(n)
  itens = []
  n.times do |i|
    itens << { "id" => i, "nome" => "item #{i}", "preco" => i * 1.5 + 0.25,
               "tags" => ["a", "b", (i % 7).to_s], "ativo" => i % 3 == 0 }
  end
  { "itens" => itens, "total" => n }
end

def somar(dados)
  soma_ids = 0
  ativos = 0
  soma_precos = 0.0
  letras = 0
  dados["itens"].each do |item|
    soma_ids += item["id"]
    ativos += 1 if item["ativo"]
    soma_precos += item["preco"]
    letras += item["nome"].length + item["tags"].length
  end
  puts [soma_ids, ativos, format("%.2f", soma_precos), letras, dados["total"]].join(" ")
end

texto = JSON.generate(montar(20_000))
somar(JSON.parse(texto))
