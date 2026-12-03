// k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
use std::collections::HashMap;

const IM: u64 = 139968;
const IA: u64 = 3877;
const IC: u64 = 29573;

fn gerar_dna(n: usize) -> String {
    let letras = b"ACGT";
    let mut dna = String::with_capacity(n);
    let mut semente = 42;
    for _ in 0..n {
        semente = (semente * IA + IC) % IM;
        dna.push(letras[(semente * 4 / IM) as usize] as char);
    }
    dna
}

fn frequencias(dna: &str, k: usize) -> HashMap<&str, usize> {
    let mut contagem = HashMap::new();
    for i in 0..dna.len() - k + 1 {
        *contagem.entry(&dna[i..i + k]).or_insert(0) += 1;
    }
    contagem
}

fn main() {
    let dna = gerar_dna(200000);
    for k in [1, 2] {
        let contagem = frequencias(&dna, k);
        let total = dna.len() - k + 1;
        let mut trechos: Vec<&str> = contagem.keys().copied().collect();
        trechos.sort_by(|a, b| contagem[b].cmp(&contagem[a]).then(a.cmp(b)));
        for trecho in trechos {
            println!("{} {}", trecho, contagem[trecho] * 100000 / total);
        }
    }
    for trecho in ["GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"] {
        let n = frequencias(&dna, trecho.len()).get(trecho).copied().unwrap_or(0);
        println!("{}\t{}", n, trecho);
    }
}
