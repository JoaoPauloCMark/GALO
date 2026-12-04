//! Análise do bytecode de uma função para o JIT: profundidade da pilha de operandos em cada
//! instrução, blocos básicos, variáveis vivas e os tipos que cada variável e cada posição da pilha
//! têm na entrada de cada bloco.
//!
//! Os tipos vêm de uma análise de fluxo de dados (interpretação abstrata) a partir das entradas:
//! constantes têm tipo conhecido, `inteiro + inteiro` dá inteiro (o estouro sai para o
//! interpretador), faixas de `para` com inteiros viram contadores, e os parâmetros e variáveis
//! recebem o tipo que tinham quando a função foi compilada (conferido na entrada). Onde dois
//! caminhos trazem tipos diferentes, o valor fica genérico (`Val`). Variáveis mortas não contam
//! na junção: uma variável que é sempre gravada antes de ser lida não perde o tipo por ter outro
//! valor no começo do laço.

use crate::bytecode::{op, Codigo, Const};
use crate::valores::{Iterador, Valor};

pub const NENHUM: u32 = u32::MAX;

/// Tipo abstrato de uma variável ou de uma posição da pilha.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum T {
    /// Sem informação (caminho ainda não visto, ou variável morta).
    Nada,
    Nulo,
    Bool,
    Int,
    Dec,
    /// Qualquer valor (o tipo só é conhecido na execução).
    Val,
    /// Iterador de faixa de inteiros (`para i de a até b`), com o contador em registradores.
    Faixa,
}

impl T {
    pub fn junta(self, o: T) -> T {
        match (self, o) {
            (T::Nada, x) | (x, T::Nada) => x,
            (a, b) if a == b => a,
            _ => T::Val,
        }
    }

    /// Tipo de um valor real (instantâneo do quadro na hora de compilar).
    pub fn de_valor(v: &Valor) -> T {
        match v {
            Valor::Nulo => T::Nulo,
            Valor::Bool(_) => T::Bool,
            Valor::Int(_) => T::Int,
            Valor::Dec(_) => T::Dec,
            Valor::Iter(it) if matches!(**it, Iterador::Faixa { .. }) => T::Faixa,
            _ => T::Val,
        }
    }

    /// Guardado em registrador (a memória do quadro fica com um valor trivial antigo).
    pub fn registrador(self) -> bool {
        matches!(self, T::Nulo | T::Bool | T::Int | T::Dec)
    }

    fn numero(self) -> bool {
        matches!(self, T::Int | T::Dec)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Estado {
    pub locais: Vec<T>,
    pub pilha: Vec<T>,
    /// Por variável: a memória do quadro guarda com certeza um valor trivial (número, booleano,
    /// nulo), mesmo que a variável esteja morta: gravar nela não precisa liberar nada.
    pub triv: Vec<bool>,
}

impl Estado {
    /// Junta `o` a este estado; devolve se mudou.
    fn juntar(&mut self, o: &Estado) -> bool {
        let mut mudou = false;
        for (a, b) in self.locais.iter_mut().zip(&o.locais) {
            let j = a.junta(*b);
            if j != *a {
                *a = j;
                mudou = true;
            }
        }
        for (a, b) in self.pilha.iter_mut().zip(&o.pilha) {
            let j = a.junta(*b);
            if j != *a {
                *a = j;
                mudou = true;
            }
        }
        for (a, b) in self.triv.iter_mut().zip(&o.triv) {
            if *a && !*b {
                *a = false;
                mudou = true;
            }
        }
        mudou
    }
}

/// O JIT gera código para a instrução (as outras saem para o interpretador).
pub fn suportada(o: u32) -> bool {
    use op::*;
    matches!(
        o,
        NOP | CONST
            | POP
            | DUP
            | LOAD_LOCAL
            | STORE_LOCAL
            | LOAD_GLOBAL
            | STORE_GLOBAL
            | ADD
            | SUB
            | MUL
            | DIV
            | IDIV
            | MOD
            | POW
            | NEG
            | POS
            | NOT
            | EQ
            | NE
            | LT
            | LE
            | GT
            | GE
            | IN
            | JUMP
            | JUMP_IF_FALSE
            | JUMP_IF_FALSE_KEEP
            | JUMP_IF_TRUE_KEEP
            | CHECK_BOOL
            | BUILD_LIST
            | BUILD_STRING
            | INDEX
            | STORE_INDEX
            | GET_FIELD
            | SET_FIELD
            | CALL
            | PRINT
            | ITER_PREPARE
            | RANGE_PREPARE
            | REPEAT_PREPARE
            | FOR_ITER
            | FOR_ITER2
            | LOAD_CELL
            | STORE_CELL
            | LOAD_FREE
            | STORE_FREE
            | ARG_MISSING
            | CHECK_TYPE
            | NEW_RECORD
            | BUILD_MAP
            | RETURN
    )
}

pub struct Analise {
    /// (opcode, argumento) de cada instrução do código original (sem as fusões da VM).
    pub ops: Vec<(u32, u32)>,
    pub n: usize,
    pub nlocais: usize,
    /// Profundidade da pilha de operandos antes de cada instrução (NENHUM: inalcançável).
    pub prof: Vec<u32>,
    /// Começa um bloco básico.
    pub lider: Vec<bool>,
    /// Variáveis vivas antes de cada instrução (`nlocais` bits por instrução).
    vivos: Vec<u64>,
    palavras: usize,
    /// Há `tente` na função: toda variável conta como viva (o tratador pode lê-las).
    pub todas_vivas: bool,
    /// Tipos na entrada de cada líder (None: o JIT nunca chega lá).
    pub estado: Vec<Option<Estado>>,
    /// Instruções onde o interpretador pode passar para o código compilado (o índice é a
    /// identificação da entrada).
    pub entradas: Vec<usize>,
    /// Tipo suposto para o resultado de cada leitura (lista, campo, chamada, global...), pelo
    /// que a compilação anterior viu; `Val` quando não há suposição.
    pub especulado: Vec<T>,
    /// Chamadas a `raiz` feitas com a instrução do processador (o resultado é decimal).
    pub raiz_chamada: Vec<bool>,
    /// Por instrução: o caminho lento já foi usado (ver `lento_visto`).
    pub lento: Vec<bool>,
    /// Por instrução (INDEX/STORE_INDEX): listas vistas (bit 0: compactas; bit 1: gerais). Sem
    /// perfil, as duas.
    pub listas: Vec<u8>,
    /// Instruções fora do trecho compilado (saem para o interpretador): no programa principal,
    /// que roda uma vez, só o laço mais externo em volta da entrada no meio dele é compilado.
    pub fora: Vec<bool>,
}

impl Analise {
    /// O caminho lento da instrução `k` já foi usado (bit 5 do perfil): a camada 2 mantém a
    /// função de apoio ali, em vez de sair para o interpretador.
    pub fn lento_visto(&self, k: usize) -> bool {
        self.lento.get(k).copied().unwrap_or(true)
    }
}

/// Instruções cujo resultado a camada 1 anota e a camada 2 pode supor.
pub fn perfilada(o: u32) -> bool {
    use op::*;
    matches!(o, INDEX | GET_FIELD | CALL | LOAD_GLOBAL | LOAD_CELL | LOAD_FREE | FOR_ITER)
}

fn suposicao(bits: u8) -> T {
    match bits {
        1 => T::Nulo,
        2 => T::Bool,
        4 => T::Int,
        8 => T::Dec,
        _ => T::Val,
    }
}

/// Efeito de uma instrução no bytecode: (sai, entra) ao seguir para a próxima, desvio (alvo,
/// efeito), se segue para a próxima.
fn efeito(co: &Codigo, o: u32, a: u32) -> Option<(i64, Option<(usize, i64)>, bool)> {
    use op::*;
    let ai = a as i64;
    let alvo = a as usize / 2;
    Some(match o {
        NOP | MAKE_CELL | BOX_LOCAL | POP_TRY => (0, None, true),
        CONST | LOAD_LOCAL | LOAD_CELL | LOAD_FREE | LOAD_GLOBAL | MAKE_FUNCTION | IMPORT_MODULE | ARG_MISSING => {
            (1, None, true)
        }
        POP | STORE_LOCAL | STORE_CELL | STORE_FREE | STORE_GLOBAL | DEFINE_GLOBAL | PRINT_REPL => (-1, None, true),
        DUP => (1, None, true),
        ADD | SUB | MUL | DIV | IDIV | MOD | POW | EQ | NE | LT | LE | GT | GE | IN | INDEX => (-1, None, true),
        NEG | POS | NOT | CHECK_BOOL | GET_FIELD | ITER_PREPARE | REPEAT_PREPARE | CHECK_TYPE => (0, None, true),
        JUMP => (0, Some((alvo, 0)), false),
        JUMP_IF_FALSE => (-1, Some((alvo, -1)), true),
        JUMP_IF_FALSE_KEEP | JUMP_IF_TRUE_KEEP => (-1, Some((alvo, 0)), true),
        BUILD_LIST | BUILD_STRING => (1 - ai, None, true),
        BUILD_MAP => (1 - 2 * ai, None, true),
        STORE_INDEX => (-3, None, true),
        SET_FIELD => (-2, None, true),
        CALL => (-ai, None, true),
        CALL_KW => {
            let total = match co.consts.get(a as usize) {
                Some(Const::Chamada(c)) => (c.npos + c.names.len()) as i64,
                _ => return None,
            };
            (-total, None, true)
        }
        RETURN | RAISE => (-1, None, false),
        PRINT => (-ai, None, true),
        RANGE_PREPARE => (if a != 0 { -2 } else { -1 }, None, true),
        FOR_ITER => (1, Some((alvo, -1)), true),
        FOR_ITER2 => (2, Some((alvo, -1)), true),
        SETUP_TRY => (0, Some((alvo, 1)), true),
        NEW_RECORD => (-ai, None, true),
        MAKE_RECORD_TYPE => {
            let k = match co.consts.get(a as usize) {
                Some(Const::Registro(r)) => r.methods.len() as i64,
                _ => return None,
            };
            (-k, None, true)
        }
        _ => return None,
    })
}

fn tipo_const(c: &Const) -> T {
    match c {
        Const::V(Valor::Nulo) => T::Nulo,
        Const::V(Valor::Bool(_)) => T::Bool,
        Const::V(Valor::Int(_)) => T::Int,
        Const::V(Valor::Dec(_)) => T::Dec,
        _ => T::Val,
    }
}

/// Tipo do resultado de uma operação binária entre tipos conhecidos.
pub fn tipo_binario(o: u32, a: T, b: T) -> T {
    use op::*;
    match o {
        ADD | SUB | MUL => match (a, b) {
            (T::Int, T::Int) => T::Int,
            (x, y) if x.numero() && y.numero() => T::Dec,
            _ => T::Val,
        },
        DIV => {
            if a.numero() && b.numero() {
                T::Dec
            } else {
                T::Val
            }
        }
        IDIV => match (a, b) {
            (T::Int, T::Int) => T::Int,
            _ => T::Val,
        },
        MOD => match (a, b) {
            (T::Int, T::Int) => T::Int,
            _ => T::Val,
        },
        EQ | NE | LT | LE | GT | GE | IN => T::Bool,
        _ => T::Val,
    }
}

impl Analise {
    pub fn vivo(&self, k: usize, l: usize) -> bool {
        self.todas_vivas || (self.vivos[k * self.palavras + l / 64] >> (l % 64)) & 1 != 0
    }

    /// Analisa `co`. `params`: tipos dos parâmetros na entrada 0 (do quadro em execução);
    /// `osr`: instrução onde o interpretador está e o estado real ali (variáveis e pilha).
    /// `raiz_global[k]`: a instrução k é um LOAD_GLOBAL de `raiz` que o gerador reconhece (a
    /// chamada logo adiante dá sempre um decimal).
    pub fn nova(co: &Codigo, params: &[T], osr: Option<(usize, Estado)>, perfil: Option<&[u8]>, raiz_global: &[bool]) -> Option<Analise> {
        let n = co.code.len() / 2;
        if n == 0 || co.code.len() % 2 != 0 {
            return None;
        }
        let nlocais = co.nlocals;
        let ops: Vec<(u32, u32)> = (0..n).map(|k| (co.code[2 * k], co.code[2 * k + 1])).collect();

        // ---- profundidade exata e sucessores no bytecode
        let mut prof = vec![NENHUM; n];
        let mut suc: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut pend = vec![0usize];
        prof[0] = 0;
        let mut tem_try = false;
        while let Some(k) = pend.pop() {
            let (o, a) = ops[k];
            if o == op::SETUP_TRY {
                tem_try = true;
            }
            let (ef, desvio, segue) = efeito(co, o, a)?;
            let p = prof[k] as i64;
            let mut seguir = |d: usize, e: i64, suc: &mut Vec<usize>| -> Option<()> {
                if d >= n || p + e < 0 {
                    return None;
                }
                let np = (p + e) as u32;
                if prof[d] == NENHUM {
                    prof[d] = np;
                    pend.push(d);
                } else if prof[d] != np {
                    return None; // alturas diferentes no mesmo ponto: o JIT não trata
                }
                suc.push(d);
                Some(())
            };
            let mut s = Vec::new();
            if let Some((d, e)) = desvio {
                seguir(d, e, &mut s)?;
            }
            if segue {
                seguir(k + 1, ef, &mut s)?;
            }
            suc[k] = s;
        }

        // ---- variáveis vivas (para trás, no bytecode inteiro: depois de uma saída o
        // interpretador continua pelos mesmos caminhos)
        let palavras = nlocais.div_ceil(64).max(1);
        let mut vivos = vec![0u64; n * palavras];
        if !tem_try {
            let mut mudou = true;
            while mudou {
                mudou = false;
                for k in (0..n).rev() {
                    if prof[k] == NENHUM {
                        continue;
                    }
                    let mut v = vec![0u64; palavras];
                    for &s in &suc[k] {
                        for w in 0..palavras {
                            v[w] |= vivos[s * palavras + w];
                        }
                    }
                    let (o, a) = ops[k];
                    let a = a as usize;
                    let ler = |l: usize, v: &mut Vec<u64>| {
                        if l < nlocais {
                            v[l / 64] |= 1 << (l % 64);
                        }
                    };
                    match o {
                        op::STORE_LOCAL | op::MAKE_CELL => {
                            if a < nlocais {
                                v[a / 64] &= !(1 << (a % 64));
                            }
                        }
                        op::LOAD_LOCAL | op::ARG_MISSING | op::LOAD_CELL | op::STORE_CELL | op::BOX_LOCAL => ler(a, &mut v),
                        op::MAKE_FUNCTION => {
                            if let Some(Const::Codigo(f)) = co.consts.get(a) {
                                for &(kind, i) in &f.free_sources {
                                    if kind == 0 {
                                        ler(i, &mut v);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    if v[..] != vivos[k * palavras..(k + 1) * palavras] {
                        vivos[k * palavras..(k + 1) * palavras].copy_from_slice(&v);
                        mudou = true;
                    }
                }
            }
        }

        // ---- chamadas a `raiz` reconhecidas: no mesmo trecho reto do LOAD_GLOBAL (sem desvios nem
        // alvos de desvio no meio), com um argumento e sem que a função saia da pilha antes
        let mut alvo_de_desvio = vec![false; n];
        for k in 0..n {
            if prof[k] == NENHUM {
                continue;
            }
            let (o, a) = ops[k];
            if matches!(
                o,
                op::JUMP | op::JUMP_IF_FALSE | op::JUMP_IF_FALSE_KEEP | op::JUMP_IF_TRUE_KEEP | op::FOR_ITER | op::FOR_ITER2 | op::SETUP_TRY
            ) && (a as usize / 2) < n
            {
                alvo_de_desvio[a as usize / 2] = true;
            }
        }
        let mut raiz_chamada = vec![false; n];
        for k0 in 0..n.min(raiz_global.len()) {
            if !raiz_global[k0] || prof[k0] == NENHUM {
                continue;
            }
            let d0 = prof[k0];
            for k in k0 + 1..n {
                let o = ops[k].0;
                if alvo_de_desvio[k] || prof[k] == NENHUM || prof[k] <= d0 {
                    break;
                }
                if ops[k] == (op::CALL, 1) && prof[k] == d0 + 2 {
                    raiz_chamada[k] = true;
                    break;
                }
                let reto = suportada(o)
                    && !matches!(
                        o,
                        op::JUMP
                            | op::JUMP_IF_FALSE
                            | op::JUMP_IF_FALSE_KEEP
                            | op::JUMP_IF_TRUE_KEEP
                            | op::FOR_ITER
                            | op::FOR_ITER2
                            | op::CALL
                            | op::RETURN
                    );
                if !reto {
                    break;
                }
            }
        }

        // ---- trecho compilado: no programa principal (roda uma vez), com entrada no meio, só o
        // laço mais externo em volta dela
        let mut fora = vec![false; n];
        if let (Some((p, _)), true) = (&osr, co.name == "<programa>") {
            let mut laco: Option<(usize, usize)> = None;
            for j in 0..n {
                let (o, a) = ops[j];
                let t = a as usize / 2;
                if o == op::JUMP && t <= j && t <= *p && *p <= j && laco.map_or(true, |(ti, tj)| t < ti || (t == ti && j > tj)) {
                    laco = Some((t, j));
                }
            }
            if let Some((ini, fim)) = laco {
                for (k, f) in fora.iter_mut().enumerate() {
                    *f = k < ini || k > fim;
                }
            }
        }

        // ---- blocos e entradas
        let mut lider = vec![false; n];
        lider[0] = true;
        let mut entradas = vec![0usize];
        for k in 0..n {
            if prof[k] == NENHUM {
                continue;
            }
            let (o, a) = ops[k];
            let alvo = a as usize / 2;
            match o {
                op::JUMP => {
                    lider[alvo] = true;
                    if k + 1 < n {
                        lider[k + 1] = true;
                    }
                    if alvo <= k && !entradas.contains(&alvo) {
                        entradas.push(alvo); // cabeçalho de laço
                    }
                }
                op::JUMP_IF_FALSE | op::JUMP_IF_FALSE_KEEP | op::JUMP_IF_TRUE_KEEP | op::FOR_ITER | op::FOR_ITER2 | op::SETUP_TRY => {
                    lider[alvo] = true;
                    if k + 1 < n {
                        lider[k + 1] = true;
                    }
                }
                op::CALL => {
                    // `raiz` vira a instrução do processador: não volta do interpretador
                    if k + 1 < n && !raiz_chamada[k] {
                        lider[k + 1] = true;
                        // volta de uma chamada a função GALO feita pelo interpretador (na camada
                        // 2, não: o interpretador volta ao código compilado no próximo cabeçalho
                        // de laço, e as entradas custam código e compilação)
                        if perfil.is_none() && !entradas.contains(&(k + 1)) {
                            entradas.push(k + 1);
                        }
                    }
                }
                _ => {
                    if (!suportada(o) || o == op::RETURN) && k + 1 < n {
                        lider[k + 1] = true;
                    }
                }
            }
        }
        if let Some((p, _)) = &osr {
            lider[*p] = true;
            if !entradas.contains(p) {
                entradas.push(*p);
            }
        }
        entradas.retain(|&e| prof[e] != NENHUM && !fora[e]);

        let mut an = Analise {
            ops,
            n,
            nlocais,
            prof,
            lider,
            vivos,
            palavras,
            todas_vivas: tem_try,
            estado: vec![None; n],
            entradas,
            especulado: vec![T::Val; n],
            raiz_chamada,
            lento: vec![perfil.is_none(); n],
            listas: vec![3; n],
            fora,
        };
        if let Some(p) = perfil {
            for k in 0..n.min(p.len()) {
                an.lento[k] = p[k] & 32 != 0;
                an.listas[k] = p[k] >> 6;
                if perfilada(an.ops[k].0) {
                    an.especulado[k] = suposicao(p[k] & 31);
                }
            }
            if std::env::var("GALO_JIT_TIPOS").is_ok() {
                for k in 0..n.min(p.len()) {
                    if perfilada(an.ops[k].0) {
                        let nome = op::NOMES.get(an.ops[k].0 as usize).copied().unwrap_or("?");
                        eprintln!("jit: {} {} {}: bits {:05b} -> {:?}", co.name, k, nome, p[k], an.especulado[k]);
                    }
                }
            }
        }

        // ---- tipos (para a frente, só pelo que o JIT executa)
        let mut inicial = Estado { locais: vec![T::Nulo; nlocais], pilha: Vec::new(), triv: vec![true; nlocais] };
        for (i, t) in params.iter().enumerate().take(nlocais) {
            inicial.locais[i] = *t;
            inicial.triv[i] = t.registrador();
        }
        let mut pend: Vec<usize> = Vec::new();
        if !an.fora[0] {
            an.semear(0, inicial, &mut pend);
        }
        if let Some((p, e)) = osr {
            an.semear(p, e, &mut pend);
        }
        an.fluxo(&mut pend, co);
        // entradas que o fluxo não alcança (depois de uma instrução que sai para o
        // interpretador): começam com tudo genérico
        loop {
            let faltando: Vec<usize> = an.entradas.iter().copied().filter(|&e| an.estado[e].is_none()).collect();
            if faltando.is_empty() {
                break;
            }
            for e in faltando {
                let est = Estado {
                    locais: vec![T::Val; nlocais],
                    pilha: vec![T::Val; an.prof[e] as usize],
                    triv: vec![false; nlocais],
                };
                an.semear(e, est, &mut pend);
            }
            an.fluxo(&mut pend, co);
        }
        Some(an)
    }

    fn semear(&mut self, k: usize, mut e: Estado, pend: &mut Vec<usize>) {
        // variáveis mortas não entram na junção
        for l in 0..self.nlocais {
            if !self.vivo(k, l) {
                e.locais[l] = T::Nada;
            }
        }
        e.pilha.truncate(self.prof[k] as usize);
        while e.pilha.len() < self.prof[k] as usize {
            e.pilha.push(T::Val);
        }
        match &mut self.estado[k] {
            None => {
                self.estado[k] = Some(e);
                pend.push(k);
            }
            Some(atual) => {
                if atual.juntar(&e) {
                    pend.push(k);
                }
            }
        }
    }

    fn fluxo(&mut self, pend: &mut Vec<usize>, co: &Codigo) {
        while let Some(l) = pend.pop() {
            let mut e = match &self.estado[l] {
                Some(e) => e.clone(),
                None => continue,
            };
            let mut k = l;
            loop {
                let saidas = self.passo(k, &mut e, co);
                match saidas {
                    Passo::Segue => {
                        k += 1;
                        if k >= self.n {
                            break;
                        }
                        if self.lider[k] {
                            self.semear(k, e, pend);
                            break;
                        }
                    }
                    Passo::Fim(sucs) => {
                        for (d, est) in sucs {
                            self.semear(d, est, pend);
                        }
                        break;
                    }
                }
            }
        }
    }

    /// Aplica a instrução `k` ao estado. `Segue`: o estado vale para a próxima instrução.
    fn passo(&self, k: usize, e: &mut Estado, co: &Codigo) -> Passo {
        use op::*;
        let (o, a) = self.ops[k];
        let au = a as usize;
        let alvo = au / 2;
        if !suportada(o) || self.fora[k] {
            return Passo::Fim(Vec::new());
        }
        let p = &mut e.pilha;
        match o {
            NOP => {}
            CONST => p.push(co.consts.get(au).map(tipo_const).unwrap_or(T::Val)),
            POP => {
                p.pop();
            }
            DUP => {
                let t = *p.last().unwrap_or(&T::Val);
                p.push(if t == T::Faixa { T::Val } else { t });
            }
            LOAD_LOCAL => {
                let t = e.locais.get(au).copied().unwrap_or(T::Val);
                p.push(if t == T::Nada { T::Val } else { t });
            }
            STORE_LOCAL => {
                let t = p.pop().unwrap_or(T::Val);
                if au < e.locais.len() {
                    e.locais[au] = if t == T::Faixa || t == T::Nada { T::Val } else { t };
                    e.triv[au] = t.registrador();
                }
            }
            LOAD_GLOBAL | LOAD_CELL | LOAD_FREE => p.push(self.especulado[k]),
            STORE_GLOBAL | STORE_CELL | STORE_FREE => {
                p.pop();
            }
            ADD | SUB | MUL | DIV | IDIV | MOD | POW | EQ | NE | LT | LE | GT | GE | IN => {
                let b = p.pop().unwrap_or(T::Val);
                let x = p.pop().unwrap_or(T::Val);
                p.push(tipo_binario(o, x, b));
            }
            NEG => {
                let t = p.pop().unwrap_or(T::Val);
                p.push(if t.numero() { t } else { T::Val });
            }
            POS => {
                let t = p.pop().unwrap_or(T::Val);
                p.push(if t.numero() { t } else { T::Val });
            }
            NOT | CHECK_BOOL => {
                p.pop();
                p.push(T::Bool);
            }
            ARG_MISSING => p.push(T::Bool),
            INDEX => {
                p.pop();
                p.pop();
                p.push(self.especulado[k]);
            }
            STORE_INDEX => {
                p.truncate(p.len().saturating_sub(3));
            }
            GET_FIELD => {
                p.pop();
                p.push(self.especulado[k]);
            }
            CHECK_TYPE => {
                p.pop();
                p.push(T::Val);
            }
            SET_FIELD => {
                p.truncate(p.len().saturating_sub(2));
            }
            BUILD_LIST | BUILD_STRING => {
                p.truncate(p.len().saturating_sub(au));
                p.push(T::Val);
            }
            NEW_RECORD => {
                p.truncate(p.len().saturating_sub(au + 1));
                p.push(T::Val);
            }
            BUILD_MAP => {
                p.truncate(p.len().saturating_sub(2 * au));
                p.push(T::Val);
            }
            PRINT => {
                p.truncate(p.len().saturating_sub(au));
            }
            CALL => {
                p.truncate(p.len().saturating_sub(au + 1));
                p.push(if self.raiz_chamada[k] { T::Dec } else { self.especulado[k] });
            }
            ITER_PREPARE => {
                p.pop();
                p.push(T::Val);
            }
            RANGE_PREPARE => {
                let n = if a != 0 { 3 } else { 2 };
                let ts: Vec<T> = p.split_off(p.len().saturating_sub(n));
                let inteiros = ts.iter().all(|t| matches!(t, T::Int | T::Val));
                p.push(if inteiros { T::Faixa } else { T::Val });
            }
            REPEAT_PREPARE => {
                let t = p.pop().unwrap_or(T::Val);
                p.push(if matches!(t, T::Int | T::Val) { T::Faixa } else { T::Val });
            }
            JUMP => {
                return Passo::Fim(vec![(alvo, e.clone())]);
            }
            RETURN => return Passo::Fim(Vec::new()),
            JUMP_IF_FALSE => {
                p.pop();
                return Passo::Fim(vec![(alvo, e.clone()), (k + 1, e.clone())]);
            }
            JUMP_IF_FALSE_KEEP | JUMP_IF_TRUE_KEEP => {
                p.pop();
                let mut salto = e.clone();
                salto.pilha.push(T::Bool);
                return Passo::Fim(vec![(alvo, salto), (k + 1, e.clone())]);
            }
            FOR_ITER | FOR_ITER2 => {
                let it = p.last().copied().unwrap_or(T::Val);
                let mut fim = e.clone();
                fim.pilha.pop();
                let mut segue = e.clone();
                if o == FOR_ITER {
                    segue.pilha.push(if it == T::Faixa { T::Int } else { self.especulado[k] });
                } else {
                    segue.pilha.push(T::Val);
                    segue.pilha.push(T::Val);
                }
                return Passo::Fim(vec![(alvo, fim), (k + 1, segue)]);
            }
            _ => return Passo::Fim(Vec::new()),
        }
        Passo::Segue
    }
}

enum Passo {
    Segue,
    Fim(Vec<(usize, Estado)>),
}
