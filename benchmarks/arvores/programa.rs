// binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
struct No {
    esq: Option<Box<No>>,
    dir: Option<Box<No>>,
}

fn criar(p: u32) -> Box<No> {
    if p == 0 {
        return Box::new(No { esq: None, dir: None });
    }
    Box::new(No {
        esq: Some(criar(p - 1)),
        dir: Some(criar(p - 1)),
    })
}

fn conferir(a: &No) -> u64 {
    match (&a.esq, &a.dir) {
        (Some(esq), Some(dir)) => 1 + conferir(esq) + conferir(dir),
        _ => 1,
    }
}

fn main() {
    let n = 14;
    let minima = 4;
    let maxima = std::cmp::max(minima + 2, n);
    println!("esticada de profundidade {}: {}", maxima + 1, conferir(&criar(maxima + 1)));
    let longa = criar(maxima);
    for p in (minima..=maxima).step_by(2) {
        let vezes = 1u64 << (maxima - p + minima);
        let mut total = 0;
        for _ in 0..vezes {
            total += conferir(&criar(p));
        }
        println!("{} árvores de profundidade {}: {}", vezes, p, total);
    }
    println!("longa de profundidade {}: {}", maxima, conferir(&longa));
}
