// binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
function criar(p) {
  if (p === 0) {
    return [null, null];
  }
  return [criar(p - 1), criar(p - 1)];
}

function conferir(a) {
  const [esq, dir] = a;
  if (esq === null) {
    return 1;
  }
  return 1 + conferir(esq) + conferir(dir);
}

function main(n) {
  const mínima = 4;
  const máxima = Math.max(mínima + 2, n);
  console.log(`esticada de profundidade ${máxima + 1}: ${conferir(criar(máxima + 1))}`);
  const longa = criar(máxima);
  for (let p = mínima; p <= máxima; p += 2) {
    const vezes = 2 ** (máxima - p + mínima);
    let total = 0;
    for (let k = 0; k < vezes; k++) {
      total += conferir(criar(p));
    }
    console.log(`${vezes} árvores de profundidade ${p}: ${total}`);
  }
  console.log(`longa de profundidade ${máxima}: ${conferir(longa)}`);
}

main(14);
