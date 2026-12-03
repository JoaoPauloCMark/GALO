// json: gera, escreve e lê de volta um documento JSON
function montar(n) {
  const itens = [];
  for (let i = 0; i < n; i++) {
    itens.push({
      id: i, nome: "item " + i, preco: i * 1.5 + 0.25,
      tags: ["a", "b", String(i % 7)], ativo: i % 3 === 0,
    });
  }
  return { itens, total: n };
}

function somar(dados) {
  let somaIds = 0;
  let ativos = 0;
  let somaPrecos = 0.0;
  let letras = 0;
  for (const item of dados.itens) {
    somaIds += item.id;
    if (item.ativo) {
      ativos++;
    }
    somaPrecos += item.preco;
    letras += item.nome.length + item.tags.length;
  }
  console.log(somaIds, ativos, somaPrecos.toFixed(2), letras, dados.total);
}

const texto = JSON.stringify(montar(20000));
somar(JSON.parse(texto));
