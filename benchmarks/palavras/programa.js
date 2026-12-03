// palavras: conta palavras de um texto (dividir texto e mapa de contagem)
const IM = 139968, IA = 3877, IC = 29573;

function gerarTexto(n) {
  const partes = [];
  let semente = 42;
  for (let k = 0; k < n; k++) {
    semente = (semente * IA + IC) % IM;
    partes.push("p" + (semente % 2000));
  }
  return partes.join(" ");
}

function contarPalavras(texto) {
  const contagem = new Map();
  for (const palavra of texto.split(" ")) {
    contagem.set(palavra, (contagem.get(palavra) ?? 0) + 1);
  }
  return contagem;
}

const contagem = contarPalavras(gerarTexto(300000));
const ordem = [...contagem.keys()].sort((x, y) =>
  contagem.get(y) - contagem.get(x) || (x < y ? -1 : x > y ? 1 : 0));
for (const palavra of ordem.slice(0, 5)) {
  console.log(palavra, contagem.get(palavra));
}
console.log(contagem.size);
