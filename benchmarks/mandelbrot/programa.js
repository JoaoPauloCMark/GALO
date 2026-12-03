// mandelbrot: pontos do conjunto numa grade (decimais em laços apertados)
function contar(n) {
  let dentro = 0;
  for (let y = 0; y < n; y++) {
    const ci = (2.0 * y) / n - 1.0;
    for (let x = 0; x < n; x++) {
      const cr = (2.0 * x) / n - 1.5;
      let zr = 0.0;
      let zi = 0.0;
      let escapou = false;
      for (let k = 0; k < 50; k++) {
        const tr = zr * zr - zi * zi + cr;
        zi = 2.0 * zr * zi + ci;
        zr = tr;
        if (zr * zr + zi * zi > 4.0) {
          escapou = true;
          break;
        }
      }
      if (!escapou) {
        dentro++;
      }
    }
  }
  return dentro;
}

console.log(contar(250));
