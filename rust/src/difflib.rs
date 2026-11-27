//! Porte de `difflib.SequenceMatcher` e `difflib.get_close_matches` do Python, usados nas
//! sugestões "Você quis dizer ...?". O resultado precisa ser idêntico ao do Python.

use std::collections::HashMap;

struct Comparador {
    a: Vec<char>,
    b: Vec<char>,
    b2j: HashMap<char, Vec<usize>>,
    fullbcount: Option<HashMap<char, i64>>,
}

impl Comparador {
    fn novo(b: &[char]) -> Comparador {
        let mut c = Comparador { a: Vec::new(), b: b.to_vec(), b2j: HashMap::new(), fullbcount: None };
        c.chain_b();
        c
    }

    fn chain_b(&mut self) {
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, &elt) in self.b.iter().enumerate() {
            b2j.entry(elt).or_default().push(i);
        }
        // autojunk: só para sequências com 200 ou mais elementos
        let n = self.b.len();
        if n >= 200 {
            let ntest = n / 100 + 1;
            let populares: Vec<char> = b2j.iter().filter(|(_, v)| v.len() > ntest).map(|(k, _)| *k).collect();
            for e in populares {
                b2j.remove(&e);
            }
        }
        self.b2j = b2j;
    }

    fn set_a(&mut self, a: &[char]) {
        self.a = a.to_vec();
    }

    fn find_longest_match(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
        let (a, b) = (&self.a, &self.b);
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(&a[i]) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = j2len.get(&(j.wrapping_sub(1))).copied().unwrap_or(0) + 1;
                    let k = if j == 0 { 1 } else { k };
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        // Estende pelos elementos que não estão em b2j (os "populares"); sem isjunk não há lixo.
        while besti > alo && bestj > blo && a[besti - 1] == b[bestj - 1] {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi && bestj + bestsize < bhi && a[besti + bestsize] == b[bestj + bestsize] {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }

    fn matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let (la, lb) = (self.a.len(), self.b.len());
        let mut queue = vec![(0usize, la, 0usize, lb)];
        let mut blocks = Vec::new();
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                blocks.push((i, j, k));
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        blocks.sort();
        // junta blocos adjacentes
        let mut out = Vec::new();
        let (mut i1, mut j1, mut k1) = (0usize, 0usize, 0usize);
        for (i2, j2, k2) in blocks {
            if i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if k1 > 0 {
                    out.push((i1, j1, k1));
                }
                i1 = i2;
                j1 = j2;
                k1 = k2;
            }
        }
        if k1 > 0 {
            out.push((i1, j1, k1));
        }
        out.push((la, lb, 0));
        out
    }

    fn ratio(&self) -> f64 {
        let m: usize = self.matching_blocks().iter().map(|b| b.2).sum();
        calc_ratio(m, self.a.len() + self.b.len())
    }

    fn quick_ratio(&mut self) -> f64 {
        if self.fullbcount.is_none() {
            let mut f = HashMap::new();
            for &c in &self.b {
                *f.entry(c).or_insert(0i64) += 1;
            }
            self.fullbcount = Some(f);
        }
        let full = self.fullbcount.as_ref().unwrap();
        let mut avail: HashMap<char, i64> = HashMap::new();
        let mut matches = 0usize;
        for &c in &self.a {
            let numb = match avail.get(&c) {
                Some(v) => *v,
                None => full.get(&c).copied().unwrap_or(0),
            };
            avail.insert(c, numb - 1);
            if numb > 0 {
                matches += 1;
            }
        }
        calc_ratio(matches, self.a.len() + self.b.len())
    }

    fn real_quick_ratio(&self) -> f64 {
        let (la, lb) = (self.a.len(), self.b.len());
        calc_ratio(la.min(lb), la + lb)
    }
}

fn calc_ratio(matches: usize, length: usize) -> f64 {
    if length > 0 {
        2.0 * matches as f64 / length as f64
    } else {
        1.0
    }
}

/// `difflib.get_close_matches(palavra, opções, n, cutoff)`.
pub fn get_close_matches(palavra: &str, opcoes: &[String], n: usize, cutoff: f64) -> Vec<String> {
    let b: Vec<char> = palavra.chars().collect();
    let mut s = Comparador::novo(&b);
    let mut resultado: Vec<(f64, String)> = Vec::new();
    for x in opcoes {
        let a: Vec<char> = x.chars().collect();
        s.set_a(&a);
        if s.real_quick_ratio() >= cutoff && s.quick_ratio() >= cutoff {
            let r = s.ratio();
            if r >= cutoff {
                resultado.push((r, x.clone()));
            }
        }
    }
    // heapq.nlargest(n, resultado): maior pontuação primeiro; empate -> maior texto
    resultado.sort_by(|p, q| q.0.partial_cmp(&p.0).unwrap().then_with(|| q.1.cmp(&p.1)));
    resultado.into_iter().take(n).map(|(_, x)| x).collect()
}

/// O nome mais parecido (ignorando acentos) entre as opções, como `_close_names` da VM.
pub fn nome_proximo(nome: &str, opcoes: &[String]) -> Option<String> {
    use crate::nomes::canonico;
    let canon: Vec<String> = opcoes.iter().map(|o| canonico(o)).collect();
    let achados = get_close_matches(&canonico(nome), &canon, 1, 0.6);
    let achado = achados.first()?;
    opcoes.iter().find(|o| canonico(o) == *achado).cloned()
}
