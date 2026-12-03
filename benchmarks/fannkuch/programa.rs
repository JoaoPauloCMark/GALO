// fannkuch-redux: permutações e inversões de prefixos (vetores e laços)
fn fannkuch(n: usize) -> (i64, i64) {
    let mut perm1: Vec<usize> = (0..n).collect();
    let mut perm = vec![0usize; n];
    let mut contagem = vec![0usize; n];
    let mut max_viradas = 0i64;
    let mut soma = 0i64;
    let mut num_perm = 0u64;
    let mut r = n;
    loop {
        while r != 1 {
            contagem[r - 1] = r;
            r -= 1;
        }
        for i in 0..n {
            perm[i] = perm1[i];
        }
        let mut viradas = 0i64;
        let mut k = perm[0];
        while k != 0 {
            let (mut i, mut j) = (0, k);
            while i < j {
                perm.swap(i, j);
                i += 1;
                j -= 1;
            }
            viradas += 1;
            k = perm[0];
        }
        if viradas > max_viradas {
            max_viradas = viradas;
        }
        soma += if num_perm % 2 == 0 { viradas } else { -viradas };
        loop {
            if r == n {
                return (soma, max_viradas);
            }
            let primeiro = perm1[0];
            for i in 0..r {
                perm1[i] = perm1[i + 1];
            }
            perm1[r] = primeiro;
            contagem[r] -= 1;
            if contagem[r] > 0 {
                break;
            }
            r += 1;
        }
        num_perm += 1;
    }
}

fn main() {
    const N: usize = 9;
    let (soma, max_viradas) = fannkuch(N);
    println!("{}", soma);
    println!("Pfannkuchen({}) = {}", N, max_viradas);
}
