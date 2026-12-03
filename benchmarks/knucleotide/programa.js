// k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
const IM = 139968, IA = 3877, IC = 29573;

function gerarDna(n) {
  const partes = [];
  let semente = 42;
  for (let k = 0; k < n; k++) {
    semente = (semente * IA + IC) % IM;
    partes.push("ACGT"[Math.floor((semente * 4) / IM)]);
  }
  return partes.join("");
}

function frequencias(dna, k) {
  const contagem = new Map();
  for (let i = 0; i < dna.length - k + 1; i++) {
    const trecho = dna.substring(i, i + k);
    contagem.set(trecho, (contagem.get(trecho) ?? 0) + 1);
  }
  return contagem;
}

const dna = gerarDna(200000);
for (const k of [1, 2]) {
  const contagem = frequencias(dna, k);
  const total = dna.length - k + 1;
  const ordem = [...contagem.keys()].sort((x, y) =>
    contagem.get(y) - contagem.get(x) || (x < y ? -1 : x > y ? 1 : 0));
  for (const trecho of ordem) {
    console.log(trecho, Math.floor((contagem.get(trecho) * 100000) / total));
  }
}
for (const trecho of ["GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"]) {
  console.log(`${frequencias(dna, trecho.length).get(trecho) ?? 0}\t${trecho}`);
}
