// mandelbrot: pontos do conjunto numa grade (decimais em laços apertados)
fn contar(n: usize) -> usize {
    let mut dentro = 0;
    for y in 0..n {
        let ci = 2.0 * y as f64 / n as f64 - 1.0;
        for x in 0..n {
            let cr = 2.0 * x as f64 / n as f64 - 1.5;
            let mut zr = 0.0;
            let mut zi = 0.0;
            let mut escapou = false;
            for _ in 0..50 {
                let tr = zr * zr - zi * zi + cr;
                zi = 2.0 * zr * zi + ci;
                zr = tr;
                if zr * zr + zi * zi > 4.0 {
                    escapou = true;
                    break;
                }
            }
            if !escapou {
                dentro += 1;
            }
        }
    }
    dentro
}

fn main() {
    println!("{}", contar(250));
}
