// regex: busca e troca com expressões regulares num texto de DNA
const IM = 139968, IA = 3877, IC = 29573;

function gerarDna(n) {
  const partes = [];
  let semente = 42;
  for (let k = 0; k < n; k++) {
    semente = (semente * IA + IC) % IM;
    partes.push("acgt"[Math.floor((semente * 4) / IM)]);
  }
  return partes.join("");
}

let dna = gerarDna(300000);
const variantes = [
  /agggtaaa|tttaccct/g, /[cgt]gggtaaa|tttaccc[acg]/g, /a[act]ggtaaa|tttacc[agt]t/g,
  /ag[act]gtaaa|tttac[agt]ct/g, /agg[act]taaa|ttta[agt]cct/g, /aggg[acg]aaa|ttt[cgt]ccct/g,
  /agggt[cgt]aa|tt[acg]accct/g, /agggta[cgt]a|t[acg]taccct/g, /agggtaa[cgt]|[acg]ttaccct/g,
];
for (const v of variantes) {
  console.log(v.source, (dna.match(v) ?? []).length);
}
for (const [padrao, novo] of [[/a[cg]t/g, "<1>"], [/g[at]c/g, "<22>"], [/tt+a/g, "-"], [/c(g|t)g/g, "$1"]]) {
  dna = dna.replace(padrao, novo);
}
console.log(dna.length);
