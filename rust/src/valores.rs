//! Valores da GALO e as regras de exibição, igualdade e tipos.
//!
//!     inteiro   -> Int(i64), ou Grande(BigInt) quando não cabe em 64 bits
//!     decimal   -> Dec(f64) (IEEE 754)
//!     texto     -> Texto (imutável, posições contadas em caracteres)
//!     booleano  -> Bool (nunca tratado como número)
//!     nulo      -> Nulo
//!     lista     -> Lista (mutável, posições a partir de 1)
//!     mapa      -> Mapa (ordem de inserção preservada)
//!     função    -> Funcao (GALO), Nativa (interna) ou Metodo (método ligado)

use crate::bytecode::Codigo;
use crate::erros::{falha_s, Res};
use crate::nomes::{canonical, canonico};
use crate::num;
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub type Mapa_<K, V> = HashMap<K, V, foldhash::fast::RandomState>;

pub fn novo_hashmap<K, V>() -> Mapa_<K, V> {
    HashMap::with_hasher(foldhash::fast::RandomState::default())
}

// ---------------------------------------------------------------- texto

/// Bytes que cabem dentro da própria `Cadeia`, sem alocação separada.
const CURTA: usize = 22;

/// Conteúdo de um texto. Os curtos (até 22 bytes: palavras, chaves de mapa, campos de CSV) ficam
/// dentro da estrutura, e o texto inteiro custa uma alocação só (a do `Rc`); os longos ficam
/// numa caixa. Ocupa 24 bytes, como uma `String`. Para ler, é um `str` (`Deref`).
#[derive(Clone)]
pub enum Cadeia {
    Curta { tamanho: u8, bytes: [u8; CURTA] },
    Longa(Box<str>),
}

impl Cadeia {
    #[inline]
    pub fn de(s: &str) -> Cadeia {
        if s.len() <= CURTA {
            let mut bytes = [0u8; CURTA];
            bytes[..s.len()].copy_from_slice(s.as_bytes());
            Cadeia::Curta { tamanho: s.len() as u8, bytes }
        } else {
            Cadeia::Longa(s.into())
        }
    }
    /// `a + b` sem passar por uma `String` quando o resultado é curto.
    pub fn juntar(a: &str, b: &str) -> Cadeia {
        let t = a.len() + b.len();
        if t <= CURTA {
            let mut bytes = [0u8; CURTA];
            bytes[..a.len()].copy_from_slice(a.as_bytes());
            bytes[a.len()..t].copy_from_slice(b.as_bytes());
            Cadeia::Curta { tamanho: t as u8, bytes }
        } else {
            let mut s = String::with_capacity(t);
            s.push_str(a);
            s.push_str(b);
            Cadeia::Longa(s.into_boxed_str())
        }
    }
    #[inline]
    pub fn as_str(&self) -> &str {
        match self {
            // SAFETY: os bytes vieram de um &str inteiro (UTF-8 válido)
            Cadeia::Curta { tamanho, bytes } => unsafe { std::str::from_utf8_unchecked(bytes.get_unchecked(..*tamanho as usize)) },
            Cadeia::Longa(b) => b,
        }
    }
    /// Cópia como `String` (método próprio: mais direto que o `ToString` via `Display`).
    #[allow(clippy::inherent_to_string_shadow_display)]
    #[inline]
    pub fn to_string(&self) -> String {
        self.as_str().to_owned()
    }
}

impl From<String> for Cadeia {
    #[inline]
    fn from(s: String) -> Cadeia {
        if s.len() <= CURTA {
            Cadeia::de(&s)
        } else {
            Cadeia::Longa(s.into_boxed_str())
        }
    }
}

impl std::ops::Deref for Cadeia {
    type Target = str;
    #[inline(always)]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Cadeia {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::borrow::Borrow<str> for Cadeia {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for Cadeia {
    #[inline]
    fn eq(&self, o: &Cadeia) -> bool {
        match (self, o) {
            // os curtos têm zeros depois do fim (toda construção parte de [0; CURTA]): basta
            // comparar a estrutura inteira, sem chamar memcmp
            (Cadeia::Curta { tamanho: a, bytes: x }, Cadeia::Curta { tamanho: b, bytes: y }) => a == b && x == y,
            // um texto de até CURTA bytes é sempre Curta, e um maior sempre Longa
            (Cadeia::Curta { .. }, Cadeia::Longa(_)) | (Cadeia::Longa(_), Cadeia::Curta { .. }) => false,
            (Cadeia::Longa(a), Cadeia::Longa(b)) => a == b,
        }
    }
}
impl Eq for Cadeia {}
impl PartialEq<str> for Cadeia {
    fn eq(&self, o: &str) -> bool {
        self.as_str() == o
    }
}
impl PartialEq<&str> for Cadeia {
    fn eq(&self, o: &&str) -> bool {
        self.as_str() == *o
    }
}
impl PartialEq<String> for Cadeia {
    fn eq(&self, o: &String) -> bool {
        self.as_str() == o.as_str()
    }
}
impl PartialOrd for Cadeia {
    fn partial_cmp(&self, o: &Cadeia) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cadeia {
    fn cmp(&self, o: &Cadeia) -> std::cmp::Ordering {
        self.as_str().cmp(o.as_str())
    }
}
impl Hash for Cadeia {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.as_str().hash(h)
    }
}
impl std::fmt::Display for Cadeia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
impl std::fmt::Debug for Cadeia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

pub struct Texto {
    pub s: Cadeia,
    /// Quantidade de caracteres (código Unicode).
    pub n: usize,
    /// Hash do conteúdo, calculado na primeira vez que o texto vira chave de mapa (0 = ainda não).
    /// Como no Python: contar com `m[t] = obter(m, t, 0) + 1` usa o mesmo texto duas vezes.
    pub hash: Cell<u64>,
}

impl Texto {
    pub fn novo(s: String) -> Rc<Texto> {
        let n = if s.is_ascii() { s.len() } else { s.chars().count() };
        Rc::new(Texto { s: Cadeia::from(s), n, hash: Cell::new(0) })
    }
    pub fn de(s: &str) -> Rc<Texto> {
        let n = if s.is_ascii() { s.len() } else { s.chars().count() };
        Rc::new(Texto { s: Cadeia::de(s), n, hash: Cell::new(0) })
    }
    /// Os dígitos de um inteiro (o mesmo que `display`), sem passar por uma `String`.
    pub fn de_inteiro(n: i64) -> Rc<Texto> {
        let mut buf = [0u8; 20];
        let mut i = buf.len();
        let mut m = n.unsigned_abs();
        loop {
            i -= 1;
            buf[i] = b'0' + (m % 10) as u8;
            m /= 10;
            if m == 0 {
                break;
            }
        }
        if n < 0 {
            i -= 1;
            buf[i] = b'-';
        }
        // SAFETY: só dígitos e o sinal (ASCII)
        Texto::de_ascii(unsafe { std::str::from_utf8_unchecked(&buf[i..]) })
    }
    /// Pedaço de um texto que já se sabe ASCII: não precisa recontar os caracteres.
    #[inline]
    pub fn de_ascii(s: &str) -> Rc<Texto> {
        debug_assert!(s.is_ascii());
        if s.len() == 1 {
            return Texto::caractere_ascii(s.as_bytes()[0]);
        }
        Rc::new(Texto { s: Cadeia::de(s), n: s.len(), hash: Cell::new(0) })
    }
    /// Os textos de um caractere ASCII são criados uma vez só e compartilhados (como no Python):
    /// `fatia(t, i, i)`, `caracteres(t)` e afins não alocam, e numa busca em mapa a chave guardada
    /// costuma ser o mesmo objeto (comparação por endereço, hash já calculado).
    pub fn caractere_ascii(b: u8) -> Rc<Texto> {
        thread_local! {
            static ASCII: Vec<Rc<Texto>> = (0u8..128).map(|b| Texto::novo((b as char).to_string())).collect();
        }
        ASCII.with(|a| a[(b & 127) as usize].clone())
    }
    pub fn ascii(&self) -> bool {
        self.n == self.s.len()
    }
    /// Caractere na posição i (0-based, já validada).
    pub fn char_em(&self, i: usize) -> char {
        if self.ascii() {
            self.s.as_bytes()[i] as char
        } else {
            self.s.chars().nth(i).unwrap()
        }
    }
    /// Deslocamento em bytes do caractere i (i pode ser n).
    pub fn byte_de(&self, i: usize) -> usize {
        if self.ascii() {
            i
        } else if i >= self.n {
            self.s.len()
        } else {
            self.s.char_indices().nth(i).map(|(b, _)| b).unwrap()
        }
    }
    /// Fatia por caracteres [a, b) (já limitadas a 0..=n).
    pub fn fatia(&self, a: usize, b: usize) -> String {
        if a >= b {
            return String::new();
        }
        let ia = self.byte_de(a);
        let ib = self.byte_de(b);
        self.s[ia..ib].to_string()
    }
}

impl PartialEq for Texto {
    fn eq(&self, o: &Texto) -> bool {
        self.s == o.s
    }
}
impl Eq for Texto {}
impl Hash for Texto {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.hash_fixo())
    }
}

impl Texto {
    /// Hash do texto, calculado uma vez e guardado (semente fixa: textos iguais têm sempre o mesmo
    /// valor; nunca é 0, que marca "ainda não calculado").
    #[inline]
    pub fn hash_fixo(&self) -> u64 {
        let v = self.hash.get();
        if v != 0 {
            v
        } else {
            self.calcular_hash()
        }
    }
    #[inline(never)]
    fn calcular_hash(&self) -> u64 {
        use std::hash::BuildHasher;
        let v = foldhash::fast::FixedState::with_seed(0x47414c4f).hash_one(self.s.as_str()) | 1;
        self.hash.set(v);
        v
    }
}

// ---------------------------------------------------------------- especificação de tipos

pub const B_INTEIRO: u16 = 1;
pub const B_DECIMAL: u16 = 2;
pub const B_TEXTO: u16 = 4;
pub const B_BOOLEANO: u16 = 8;
pub const B_LISTA: u16 = 16;
pub const B_MAPA: u16 = 32;
pub const B_NULO: u16 = 64;
pub const B_FUNCAO: u16 = 128;

fn bit_do_nome(n: &str) -> u16 {
    match n {
        "inteiro" => B_INTEIRO,
        "decimal" => B_DECIMAL,
        "texto" => B_TEXTO,
        "booleano" => B_BOOLEANO,
        "lista" => B_LISTA,
        "mapa" => B_MAPA,
        "nulo" => B_NULO,
        "função" => B_FUNCAO,
        _ => 0,
    }
}

/// Tupla de nomes de tipos aceitos (anotação `como ...`).
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub nomes: Vec<String>,
    pub mascara: u16,
    /// Nomes que não são tipos básicos (registros, objetos internos...).
    pub outros: Vec<String>,
}

impl Spec {
    pub fn novo(nomes: Vec<String>) -> Spec {
        let mut mascara = 0;
        let mut outros = Vec::new();
        for n in &nomes {
            let b = bit_do_nome(n);
            if b == 0 {
                outros.push(n.clone());
            }
            mascara |= b;
        }
        Spec { nomes, mascara, outros }
    }
    pub fn contem(&self, nome: &str) -> bool {
        self.nomes.iter().any(|n| n == nome)
    }
}

// ---------------------------------------------------------------- coleções

/// Posição de um contêiner no registro do coletor de ciclos (0: fora do registro). O próprio
/// objeto sai do registro quando é liberado (`Drop`), então o registro só tem objetos vivos.
pub struct Rastro(Cell<u32>);

impl Rastro {
    #[inline(always)]
    pub const fn novo() -> Rastro {
        Rastro(Cell::new(0))
    }
    #[inline(always)]
    pub fn get(&self) -> u32 {
        self.0.get()
    }
    #[inline(always)]
    pub fn set(&self, v: u32) {
        self.0.set(v)
    }
}

macro_rules! sai_do_registro {
    ($($t:ty),*) => {$(
        impl Drop for $t {
            #[inline]
            fn drop(&mut self) {
                let s = self.gc.get();
                if s != 0 {
                    crate::coletor::remover(s);
                }
            }
        }
    )*};
}
sai_do_registro!(Lista, Mapa, Registro, Celula, Closure, Metodo, TipoRegistro);

// `repr(C)` (aqui, em `Itens` e em `Registro`): o código compilado (jit) lê os itens direto.
#[repr(C)]
pub struct Lista {
    pub itens: RefCell<Itens>,
    /// Uma lista só de valores simples (textos, números...) não aponta para nenhum contêiner e
    /// não pode fazer parte de um ciclo: fica fora do registro do coletor. Ela entra quando
    /// recebe um contêiner (`Lista::recebe`).
    pub gc: Rastro,
}

impl Lista {
    /// Chamar ao pôr `v` na lista (adicionar, inserir, lista[i] = v).
    #[inline]
    pub fn recebe(self: &Rc<Lista>, v: &Valor) {
        if self.gc.get() == 0 && v.eh_conteiner() {
            crate::coletor::rastrear_lista(self);
        }
    }
}

/// Os itens de uma lista. Listas só de inteiros, só de decimais ou só de booleanos ficam
/// compactas (8, 8 e 1 byte por item, sem contagem de referências), o que o interpretador e o
/// código compilado (jit) aproveitam; um item de outro tipo torna a lista geral (`generalizar`),
/// de uma vez. Para quem usa a lista, nada muda: os itens são sempre `Valor`.
#[derive(Clone)]
#[repr(C, u64)]
pub enum Vetor {
    Valores(Vec<Valor>),
    Inteiros(Vec<i64>),
    Decimais(Vec<f64>),
    Booleanos(Vec<bool>),
}

impl Default for Vetor {
    fn default() -> Vetor {
        Vetor::Valores(Vec::new())
    }
}

/// Itens de um `Vetor`, um a um (cópias).
pub enum VetorIter<'a> {
    Valores(std::slice::Iter<'a, Valor>),
    Inteiros(std::slice::Iter<'a, i64>),
    Decimais(std::slice::Iter<'a, f64>),
    Booleanos(std::slice::Iter<'a, bool>),
}

impl Iterator for VetorIter<'_> {
    type Item = Valor;
    #[inline]
    fn next(&mut self) -> Option<Valor> {
        match self {
            VetorIter::Valores(i) => i.next().map(Valor::copia),
            VetorIter::Inteiros(i) => i.next().map(|&x| Valor::Int(x)),
            VetorIter::Decimais(i) => i.next().map(|&x| Valor::Dec(x)),
            VetorIter::Booleanos(i) => i.next().map(|&x| Valor::Bool(x)),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = match self {
            VetorIter::Valores(i) => i.len(),
            VetorIter::Inteiros(i) => i.len(),
            VetorIter::Decimais(i) => i.len(),
            VetorIter::Booleanos(i) => i.len(),
        };
        (n, Some(n))
    }
}

impl ExactSizeIterator for VetorIter<'_> {}

impl DoubleEndedIterator for VetorIter<'_> {
    fn next_back(&mut self) -> Option<Valor> {
        match self {
            VetorIter::Valores(i) => i.next_back().map(Valor::copia),
            VetorIter::Inteiros(i) => i.next_back().map(|&x| Valor::Int(x)),
            VetorIter::Decimais(i) => i.next_back().map(|&x| Valor::Dec(x)),
            VetorIter::Booleanos(i) => i.next_back().map(|&x| Valor::Bool(x)),
        }
    }
}

impl Vetor {
    /// Lista geral (os itens como estão).
    pub fn de_valores(v: Vec<Valor>) -> Vetor {
        Vetor::Valores(v)
    }
    /// Lista compacta se todos os itens forem do mesmo tipo simples (inteiro, decimal ou
    /// booleano); senão, geral.
    pub fn compacto(v: Vec<Valor>) -> Vetor {
        match v.first() {
            Some(Valor::Int(_)) if v.iter().all(|x| matches!(x, Valor::Int(_))) => {
                Vetor::Inteiros(v.iter().map(|x| if let Valor::Int(i) = x { *i } else { 0 }).collect())
            }
            Some(Valor::Dec(_)) if v.iter().all(|x| matches!(x, Valor::Dec(_))) => {
                Vetor::Decimais(v.iter().map(|x| if let Valor::Dec(f) = x { *f } else { 0.0 }).collect())
            }
            Some(Valor::Bool(_)) if v.iter().all(|x| matches!(x, Valor::Bool(_))) => {
                Vetor::Booleanos(v.iter().map(|x| matches!(x, Valor::Bool(true))).collect())
            }
            _ => Vetor::Valores(v),
        }
    }
    /// Move `n` valores a partir de `p` para um vetor novo (compacto se forem todos do mesmo
    /// tipo simples).
    ///
    /// # Safety
    /// `p..p+n` são valores válidos, que passam a ser do vetor (quem chama não os libera).
    pub unsafe fn da_memoria(p: *const Valor, n: usize) -> Vetor {
        let s = std::slice::from_raw_parts(p, n);
        match s.first() {
            Some(Valor::Int(_)) if s.iter().all(|x| matches!(x, Valor::Int(_))) => {
                Vetor::Inteiros(s.iter().map(|x| if let Valor::Int(i) = x { *i } else { 0 }).collect())
            }
            Some(Valor::Dec(_)) if s.iter().all(|x| matches!(x, Valor::Dec(_))) => {
                Vetor::Decimais(s.iter().map(|x| if let Valor::Dec(f) = x { *f } else { 0.0 }).collect())
            }
            Some(Valor::Bool(_)) if s.iter().all(|x| matches!(x, Valor::Bool(_))) => {
                Vetor::Booleanos(s.iter().map(|x| matches!(x, Valor::Bool(true))).collect())
            }
            _ => {
                let mut v: Vec<Valor> = Vec::with_capacity(n);
                std::ptr::copy_nonoverlapping(p, v.as_mut_ptr(), n);
                v.set_len(n);
                Vetor::Valores(v)
            }
        }
    }
    /// `n` cópias de `v` (compacta quando `v` é inteiro, decimal ou booleano).
    pub fn repetido(n: usize, v: &Valor) -> Vetor {
        match v {
            Valor::Int(i) => Vetor::Inteiros(vec![*i; n]),
            Valor::Dec(f) => Vetor::Decimais(vec![*f; n]),
            Valor::Bool(b) => Vetor::Booleanos(vec![*b; n]),
            _ => Vetor::Valores(vec![v.clone(); n]),
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Vetor::Valores(v) => v.len(),
            Vetor::Inteiros(v) => v.len(),
            Vetor::Decimais(v) => v.len(),
            Vetor::Booleanos(v) => v.len(),
        }
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Cópia do item `i` (0 é o primeiro).
    #[inline]
    pub fn get(&self, i: usize) -> Option<Valor> {
        match self {
            Vetor::Valores(v) => v.get(i).map(Valor::copia),
            Vetor::Inteiros(v) => v.get(i).map(|&x| Valor::Int(x)),
            Vetor::Decimais(v) => v.get(i).map(|&x| Valor::Dec(x)),
            Vetor::Booleanos(v) => v.get(i).map(|&x| Valor::Bool(x)),
        }
    }
    /// Cópia do item `i`, sem conferir o limite.
    ///
    /// # Safety
    /// `i < self.len()`.
    #[inline(always)]
    pub unsafe fn item(&self, i: usize) -> Valor {
        match self {
            Vetor::Valores(v) => v.get_unchecked(i).copia(),
            Vetor::Inteiros(v) => Valor::Int(*v.get_unchecked(i)),
            Vetor::Decimais(v) => Valor::Dec(*v.get_unchecked(i)),
            Vetor::Booleanos(v) => Valor::Bool(*v.get_unchecked(i)),
        }
    }
    /// O item `i` (que precisa existir) é nulo?
    #[inline]
    pub fn eh_nulo(&self, i: usize) -> bool {
        matches!(self, Vetor::Valores(v) if matches!(v[i], Valor::Nulo))
    }
    pub fn first(&self) -> Option<Valor> {
        self.get(0)
    }
    pub fn last(&self) -> Option<Valor> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }
    pub fn iter(&self) -> VetorIter<'_> {
        match self {
            Vetor::Valores(v) => VetorIter::Valores(v.iter()),
            Vetor::Inteiros(v) => VetorIter::Inteiros(v.iter()),
            Vetor::Decimais(v) => VetorIter::Decimais(v.iter()),
            Vetor::Booleanos(v) => VetorIter::Booleanos(v.iter()),
        }
    }
    pub fn to_vec(&self) -> Vec<Valor> {
        match self {
            Vetor::Valores(v) => v.to_vec(),
            _ => self.iter().collect(),
        }
    }
    /// Os itens como `Valor` (emprestados se a lista é geral; copiados se é compacta).
    pub fn valores(&self) -> std::borrow::Cow<'_, [Valor]> {
        match self {
            Vetor::Valores(v) => std::borrow::Cow::Borrowed(v.as_slice()),
            _ => std::borrow::Cow::Owned(self.iter().collect()),
        }
    }
    /// Pode guardar algum contêiner (lista, mapa...)? As compactas não.
    pub fn geral(&self) -> bool {
        matches!(self, Vetor::Valores(_))
    }
    /// Torna a lista geral (os itens viram `Valor`).
    pub fn generalizar(&mut self) {
        if !self.geral() {
            let v = self.to_vec();
            *self = Vetor::Valores(v);
        }
    }
    /// O vetor de `Valor` da lista (que passa a ser geral), para mudanças quaisquer.
    pub fn valores_mut(&mut self) -> &mut Vec<Valor> {
        self.generalizar();
        match self {
            Vetor::Valores(v) => v,
            _ => unreachable!(),
        }
    }
    /// Prepara para receber `v`: uma lista vazia adota o tipo compacto de `v`; uma compacta de
    /// outro tipo vira geral.
    #[inline]
    fn acomodar(&mut self, v: &Valor) {
        let ok = match (&*self, v) {
            (Vetor::Valores(x), _) => {
                if x.is_empty() && x.capacity() == 0 {
                    match v {
                        Valor::Int(_) => *self = Vetor::Inteiros(Vec::new()),
                        Valor::Dec(_) => *self = Vetor::Decimais(Vec::new()),
                        Valor::Bool(_) => *self = Vetor::Booleanos(Vec::new()),
                        _ => {}
                    }
                }
                true
            }
            (Vetor::Inteiros(_), Valor::Int(_)) | (Vetor::Decimais(_), Valor::Dec(_)) | (Vetor::Booleanos(_), Valor::Bool(_)) => true,
            _ => false,
        };
        if !ok {
            self.generalizar();
        }
    }
    pub fn push(&mut self, v: Valor) {
        self.acomodar(&v);
        match (self, v) {
            (Vetor::Valores(x), v) => x.push(v),
            (Vetor::Inteiros(x), Valor::Int(i)) => x.push(i),
            (Vetor::Decimais(x), Valor::Dec(f)) => x.push(f),
            (Vetor::Booleanos(x), Valor::Bool(b)) => x.push(b),
            _ => unreachable!(),
        }
    }
    pub fn insert(&mut self, i: usize, v: Valor) {
        self.acomodar(&v);
        match (self, v) {
            (Vetor::Valores(x), v) => x.insert(i, v),
            (Vetor::Inteiros(x), Valor::Int(n)) => x.insert(i, n),
            (Vetor::Decimais(x), Valor::Dec(f)) => x.insert(i, f),
            (Vetor::Booleanos(x), Valor::Bool(b)) => x.insert(i, b),
            _ => unreachable!(),
        }
    }
    pub fn remove(&mut self, i: usize) -> Valor {
        match self {
            Vetor::Valores(x) => x.remove(i),
            Vetor::Inteiros(x) => Valor::Int(x.remove(i)),
            Vetor::Decimais(x) => Valor::Dec(x.remove(i)),
            Vetor::Booleanos(x) => Valor::Bool(x.remove(i)),
        }
    }
    /// Grava `v` no item `i` (que precisa existir). Devolve o item antigo quando ele pode precisar
    /// ser liberado (lista geral), para quem chama liberar depois de soltar o empréstimo.
    #[inline(always)]
    pub fn gravar(&mut self, i: usize, v: Valor) -> Option<Valor> {
        // (nas compactas, `v` é trivial: `forget` evita a liberação genérica)
        match (&mut *self, &v) {
            (Vetor::Valores(x), _) => Some(std::mem::replace(&mut x[i], v)),
            (Vetor::Inteiros(x), Valor::Int(n)) => {
                x[i] = *n;
                std::mem::forget(v);
                None
            }
            (Vetor::Decimais(x), Valor::Dec(f)) => {
                x[i] = *f;
                std::mem::forget(v);
                None
            }
            (Vetor::Booleanos(x), Valor::Bool(b)) => {
                x[i] = *b;
                std::mem::forget(v);
                None
            }
            _ => Some(self.trocar(i, v)),
        }
    }
    /// Troca o item `i` por `v` (que precisa existir) e devolve o antigo.
    #[inline]
    pub fn trocar(&mut self, i: usize, v: Valor) -> Valor {
        match (&mut *self, &v) {
            (Vetor::Valores(x), _) => return std::mem::replace(&mut x[i], v),
            (Vetor::Inteiros(x), Valor::Int(n)) => {
                let a = Valor::Int(std::mem::replace(&mut x[i], *n));
                std::mem::forget(v);
                return a;
            }
            (Vetor::Decimais(x), Valor::Dec(f)) => {
                let a = Valor::Dec(std::mem::replace(&mut x[i], *f));
                std::mem::forget(v);
                return a;
            }
            (Vetor::Booleanos(x), Valor::Bool(b)) => {
                let a = Valor::Bool(std::mem::replace(&mut x[i], *b));
                std::mem::forget(v);
                return a;
            }
            _ => {}
        }
        std::mem::replace(&mut self.valores_mut()[i], v)
    }
    pub fn clear(&mut self) {
        *self = Vetor::Valores(Vec::new());
    }
    pub fn truncate(&mut self, n: usize) {
        match self {
            Vetor::Valores(x) => x.truncate(n),
            Vetor::Inteiros(x) => x.truncate(n),
            Vetor::Decimais(x) => x.truncate(n),
            Vetor::Booleanos(x) => x.truncate(n),
        }
    }
    pub fn reverse(&mut self) {
        match self {
            Vetor::Valores(x) => x.reverse(),
            Vetor::Inteiros(x) => x.reverse(),
            Vetor::Decimais(x) => x.reverse(),
            Vetor::Booleanos(x) => x.reverse(),
        }
    }
    /// Junta os itens de `outro` no fim.
    pub fn extend_from(&mut self, outro: &Vetor) {
        match (&mut *self, outro) {
            (Vetor::Inteiros(x), Vetor::Inteiros(y)) => x.extend_from_slice(y),
            (Vetor::Decimais(x), Vetor::Decimais(y)) => x.extend_from_slice(y),
            (Vetor::Booleanos(x), Vetor::Booleanos(y)) => x.extend_from_slice(y),
            _ => {
                if self.is_empty() && !outro.geral() {
                    *self = outro.clone();
                } else {
                    self.valores_mut().extend(outro.iter());
                }
            }
        }
    }
    /// Os itens de `a` a `b` (sem `b`), com a mesma representação.
    pub fn fatia(&self, a: usize, b: usize) -> Vetor {
        match self {
            Vetor::Valores(x) => Vetor::Valores(x[a..b].to_vec()),
            Vetor::Inteiros(x) => Vetor::Inteiros(x[a..b].to_vec()),
            Vetor::Decimais(x) => Vetor::Decimais(x[a..b].to_vec()),
            Vetor::Booleanos(x) => Vetor::Booleanos(x[a..b].to_vec()),
        }
    }
}

/// Os itens de uma lista, com cópia sob demanda. O `para cada` percorre um instantâneo da lista
/// (mudanças dentro do laço não alteram as voltas). Em vez de copiar a lista inteira no começo,
/// o laço passa o vetor para um `Rc` compartilhado (uma vez) e guarda uma referência; só uma
/// escrita *durante* o laço faz a cópia (`Rc::make_mut` no `DerefMut`). Listas que nunca são
/// percorridas ficam com o vetor solto, sem a alocação do `Rc`. Ler é igual a ler o `Vetor`.
///
/// As quatro primeiras variantes são as do `Vetor`, com o mesmo layout (`repr(C, u64)`: o tipo em
/// 8 bytes e o conteúdo depois): um `Itens` próprio é lido como `Vetor` sem conversão, e a lista
/// não fica maior por ter dois tipos.
#[repr(C, u64)]
pub enum Itens {
    Valores(Vec<Valor>),
    Inteiros(Vec<i64>),
    Decimais(Vec<f64>),
    Booleanos(Vec<bool>),
    Compartilhado(Rc<Vetor>),
}

const _: () = assert!(std::mem::size_of::<Itens>() == std::mem::size_of::<Vetor>());
const _: () = assert!(std::mem::align_of::<Itens>() == std::mem::align_of::<Vetor>());

impl Default for Itens {
    fn default() -> Itens {
        Itens::Valores(Vec::new())
    }
}

impl Itens {
    pub fn novo(v: Vec<Valor>) -> Itens {
        Itens::Valores(v)
    }
    pub fn de(v: Vetor) -> Itens {
        // SAFETY: mesmo tamanho e layout; as variantes 0 a 3 são as mesmas
        unsafe { std::mem::transmute::<Vetor, Itens>(v) }
    }
    /// Instantâneo para percorrer (não copia os itens).
    pub fn instantaneo(&mut self) -> Rc<Vetor> {
        if !matches!(self, Itens::Compartilhado(_)) {
            let v = std::mem::take(&mut **self);
            *self = Itens::Compartilhado(Rc::new(v));
        }
        match self {
            Itens::Compartilhado(rc) => rc.clone(),
            _ => unreachable!(),
        }
    }
    /// Algum laço ainda percorre este mesmo vetor?
    pub fn compartilhado(&self) -> bool {
        matches!(self, Itens::Compartilhado(rc) if Rc::strong_count(rc) > 1)
    }
}

impl std::ops::Deref for Itens {
    type Target = Vetor;
    #[inline(always)]
    fn deref(&self) -> &Vetor {
        match self {
            Itens::Compartilhado(rc) => rc,
            // SAFETY: variantes 0 a 3, com o layout das do Vetor
            _ => unsafe { &*(self as *const Itens as *const Vetor) },
        }
    }
}

impl std::ops::DerefMut for Itens {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Vetor {
        // nenhum laço percorre mais o instantâneo: volta a ser próprio (sem copiar)
        if matches!(self, Itens::Compartilhado(rc) if Rc::strong_count(rc) == 1 && Rc::weak_count(rc) == 0) {
            if let Itens::Compartilhado(rc) = std::mem::take(self) {
                *self = match Rc::try_unwrap(rc) {
                    Ok(v) => Itens::de(v),
                    Err(rc) => Itens::Compartilhado(rc),
                };
            }
        }
        let p = self as *mut Itens;
        // SAFETY: como no Deref; um Vetor gravado aqui é um Itens válido (variantes 0 a 3)
        unsafe {
            match &mut *p {
                Itens::Compartilhado(rc) => Rc::make_mut(rc),
                _ => &mut *(p as *mut Vetor),
            }
        }
    }
}

/// Chave normalizada de mapa: `1` e `1.0` são a mesma chave; `verdadeiro` e `1` não.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Chave {
    Nulo,
    Bool(bool),
    Int(i64),
    Grande(BigInt),
    Dec(u64),
    Texto(Rc<Texto>),
}

pub fn chave_de(v: &Valor) -> Option<Chave> {
    Some(match v {
        Valor::Nulo => Chave::Nulo,
        Valor::Bool(b) => Chave::Bool(*b),
        Valor::Int(i) => Chave::Int(*i),
        Valor::Grande(g) => Chave::Grande((**g).clone()),
        Valor::Texto(t) => Chave::Texto(t.clone()),
        Valor::Dec(x) => {
            let x = *x;
            if num::eh_inteiro_decimal(x) {
                let b = num::truncar(x);
                match b.to_i64() {
                    Some(i) => Chave::Int(i),
                    None => Chave::Grande(b),
                }
            } else if x.is_nan() {
                Chave::Dec(f64::NAN.to_bits())
            } else {
                Chave::Dec(x.to_bits())
            }
        }
        _ => return None,
    })
}

/// Pode ser chave de mapa? (nulo, booleano, número ou texto)
#[inline]
pub fn eh_chave(v: &Valor) -> bool {
    matches!(v, Valor::Nulo | Valor::Bool(_) | Valor::Int(_) | Valor::Grande(_) | Valor::Dec(_) | Valor::Texto(_))
}

#[inline(always)]
fn hash_int(i: i64) -> u64 {
    // multiplicar por um ímpar é uma bijeção: inteiros diferentes nunca têm o mesmo hash
    (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Hash de uma chave normalizada.
fn hash_da_chave(c: &Chave) -> u64 {
    use std::hash::BuildHasher;
    match c {
        Chave::Texto(t) => t.hash_fixo(),
        Chave::Int(i) => hash_int(*i),
        Chave::Nulo => 0x6e75_6c6f_6e75_6c6f,
        Chave::Bool(b) => 0x626f_6f6c_0000_0000 | *b as u64,
        Chave::Dec(bits) => (bits ^ 0x0dec_0dec_0dec_0dec).wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
        Chave::Grande(g) => foldhash::fast::FixedState::with_seed(0x6772_616e).hash_one(g),
    }
}

/// Hash da chave `v` (None se `v` não pode ser chave): chaves iguais pela regra de `chave_de`
/// (`1` e `1.0`, por exemplo) têm o mesmo hash. Textos usam o hash guardado no próprio texto.
#[inline]
fn hash_de_chave(v: &Valor) -> Option<u64> {
    match v {
        Valor::Texto(t) => Some(t.hash_fixo()),
        Valor::Int(i) => Some(hash_int(*i)),
        _ => chave_de(v).map(|c| hash_da_chave(&c)),
    }
}

/// A chave `k` (qualquer valor) é igual à chave guardada `kv`? (a regra de `chave_de`)
#[inline]
fn chave_igual(k: &Valor, kv: &Valor) -> bool {
    match (k, kv) {
        (Valor::Texto(a), Valor::Texto(b)) => Rc::ptr_eq(a, b) || a.s == b.s,
        (Valor::Texto(_), _) | (_, Valor::Texto(_)) => false,
        (Valor::Int(a), Valor::Int(b)) => a == b,
        _ => match (chave_de(k), chave_de(kv)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

/// Índice hash de um mapa grande: hash da chave -> posição da entrada. As chaves ficam só nas
/// entradas (o índice não guarda cópias delas), e a busca compara a chave da entrada achada.
#[derive(Default)]
struct Indice {
    por_hash: std::collections::HashMap<u64, u32, foldhash::fast::RandomState>,
    /// Chaves cujo hash já pertence a outra chave do mapa (raríssimo): chave -> posição.
    colisoes: Mapa_<Chave, u32>,
}

/// Entradas na ordem de inserção. Acima de `MAPA_PEQUENO` entradas há também um índice hash
/// (`Indice`); até lá, a busca percorre as entradas, o que é mais rápido que calcular o hash e
/// poupa a tabela (a maioria dos mapas é pequena: um objeto JSON, um registro de banco, as opções
/// de uma função).
#[derive(Default)]
pub struct MapaInterno {
    entradas: Vec<Option<(Valor, Valor)>>,
    indice: Option<Box<Indice>>,
    vivos: usize,
}

const MAPA_PEQUENO: usize = 8;

impl MapaInterno {
    /// Posição da entrada viva com a chave `k` (`h`: o hash de `k`, se já calculado).
    #[inline]
    fn posicao(&self, k: &Valor) -> Option<usize> {
        match &self.indice {
            None => {
                // mapa pequeno: percorre as entradas; com chave de texto, compara endereço e
                // conteúdo direto (sem passar pela regra geral de `chave_igual`)
                if let Valor::Texto(t) = k {
                    return self.entradas.iter().position(|e| match e {
                        Some((Valor::Texto(kt), _)) => Rc::ptr_eq(t, kt) || t.s == kt.s,
                        _ => false,
                    });
                }
                self.entradas.iter().position(|e| matches!(e, Some((kv, _)) if chave_igual(k, kv)))
            }
            Some(ix) => {
                let h = hash_de_chave(k)?;
                let i = *ix.por_hash.get(&h)? as usize;
                if let Some((kv, _)) = &self.entradas[i] {
                    let igual = match (k, kv) {
                        (Valor::Texto(a), Valor::Texto(b)) => Rc::ptr_eq(a, b) || a.s == b.s,
                        _ => chave_igual(k, kv),
                    };
                    if igual {
                        return Some(i);
                    }
                }
                if ix.colisoes.is_empty() {
                    return None;
                }
                ix.colisoes.get(&chave_de(k)?).map(|&i| i as usize)
            }
        }
    }
    /// Põe no índice a chave `k` (válida, ainda ausente) da entrada `i`.
    fn indexar(ix: &mut Indice, k: &Valor, i: usize) {
        let h = hash_de_chave(k).expect("chave de mapa válida");
        match ix.por_hash.entry(h) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(i as u32);
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                ix.colisoes.insert(chave_de(k).expect("chave de mapa válida"), i as u32);
            }
        }
    }
    fn criar_indice(&mut self) {
        let mut ix = Box::<Indice>::default();
        ix.por_hash.reserve(self.vivos);
        for (i, e) in self.entradas.iter().enumerate() {
            if let Some((k, _)) = e {
                Self::indexar(&mut ix, k, i);
            }
        }
        self.indice = Some(ix);
    }
    pub fn len(&self) -> usize {
        self.vivos
    }
    /// O valor da chave `k` (qualquer valor: se não pode ser chave, não está no mapa).
    #[inline]
    pub fn obter_ref(&self, k: &Valor) -> Option<&Valor> {
        let i = self.posicao(k)?;
        self.entradas[i].as_ref().map(|e| &e.1)
    }
    pub fn obter(&self, k: &Valor) -> Option<Valor> {
        self.obter_ref(k).map(|v| v.copia())
    }
    pub fn contem(&self, k: &Valor) -> bool {
        self.posicao(k).is_some()
    }
    /// Grava `v` na chave `k`, que precisa ser válida (`eh_chave`).
    pub fn por_valida(&mut self, k: Valor, v: Valor) {
        debug_assert!(eh_chave(&k));
        if let Some(i) = self.posicao(&k) {
            if let Some(e) = self.entradas[i].as_mut() {
                e.1 = v;
                return;
            }
        }
        let i = self.entradas.len();
        if let Some(ix) = &mut self.indice {
            Self::indexar(ix, &k, i);
        }
        self.entradas.push(Some((k, v)));
        self.vivos += 1;
        if self.indice.is_none() && self.vivos > MAPA_PEQUENO {
            self.criar_indice();
        }
    }
    pub fn remover(&mut self, k: &Valor) -> Option<Valor> {
        let i = self.posicao(k)?;
        if let Some(ix) = &mut self.indice {
            let h = hash_de_chave(k).expect("chave de mapa válida");
            if ix.por_hash.get(&h) == Some(&(i as u32)) {
                ix.por_hash.remove(&h);
                // uma chave com o mesmo hash que estava nas colisões passa para o lugar desta
                if !ix.colisoes.is_empty() {
                    let mover = ix.colisoes.iter().find(|(c, _)| hash_da_chave(c) == h).map(|(c, &j)| (c.clone(), j));
                    if let Some((c, j)) = mover {
                        ix.colisoes.remove(&c);
                        ix.por_hash.insert(h, j);
                    }
                }
            } else {
                ix.colisoes.remove(&chave_de(k).expect("chave de mapa válida"));
            }
        }
        let e = self.entradas[i].take();
        self.vivos -= 1;
        if self.entradas.len() > 32 && self.vivos * 2 < self.entradas.len() {
            self.compactar();
        }
        e.map(|e| e.1)
    }
    fn compactar(&mut self) {
        let antigas = std::mem::take(&mut self.entradas);
        self.entradas = antigas.into_iter().flatten().map(Some).collect();
        if self.vivos > MAPA_PEQUENO {
            self.criar_indice();
        } else {
            self.indice = None;
        }
    }
    pub fn limpar(&mut self) {
        self.entradas.clear();
        self.indice = None;
        self.vivos = 0;
    }
    pub fn chaves(&self) -> Vec<Valor> {
        self.entradas.iter().flatten().map(|e| e.0.clone()).collect()
    }
    pub fn valores(&self) -> Vec<Valor> {
        self.entradas.iter().flatten().map(|e| e.1.clone()).collect()
    }
    pub fn itens(&self) -> Vec<(Valor, Valor)> {
        self.entradas.iter().flatten().map(|e| (e.0.clone(), e.1.clone())).collect()
    }
    pub fn iter(&self) -> impl Iterator<Item = &(Valor, Valor)> {
        self.entradas.iter().flatten()
    }
    pub fn copia(&self) -> MapaInterno {
        let mut m = MapaInterno::default();
        for (k, v) in self.iter() {
            m.por_valida(k.clone(), v.clone());
        }
        m
    }
    /// Resolve `mapa.campo`: busca exata; depois, ignorando acentos.
    pub fn achar_campo(&self, nome: &str) -> Option<Valor> {
        let exato = Valor::Texto(Texto::de(nome));
        if let Some(i) = self.posicao(&exato) {
            if let Some(e) = &self.entradas[i] {
                return Some(e.0.clone());
            }
        }
        let cn = canonical(nome);
        for (k, _) in self.iter() {
            if let Valor::Texto(t) = k {
                if canonical(&t.s) == cn {
                    return Some(k.clone());
                }
            }
        }
        None
    }
}

pub struct Mapa {
    pub m: RefCell<MapaInterno>,
    /// Como nas listas: um mapa só com valores simples (o caso comum, como um objeto JSON) fica
    /// fora do registro do coletor até receber um contêiner. As chaves nunca são contêineres.
    pub gc: Rastro,
}

impl Mapa {
    pub fn obter(&self, k: &Valor) -> Option<Valor> {
        self.m.borrow().obter(k)
    }
    pub fn len(&self) -> usize {
        self.m.borrow().len()
    }
    /// Mapa fora do registro do coletor (para uso interno que nunca guarda contêineres).
    pub fn novo_interno(m: MapaInterno) -> Rc<Mapa> {
        Rc::new(Mapa { m: RefCell::new(m), gc: Rastro::novo() })
    }
    #[inline]
    fn recebe(self: &Rc<Mapa>, v: &Valor) {
        if self.gc.get() == 0 && v.eh_conteiner() {
            crate::coletor::rastrear_mapa(self);
        }
    }
    /// `mapa[k] = v`, com o erro G321 para chaves inválidas.
    pub fn por(self: &Rc<Mapa>, k: Valor, v: Valor) -> Res<()> {
        validar_chave(&k)?;
        self.recebe(&v);
        self.m.borrow_mut().por_valida(k, v);
        Ok(())
    }
    pub fn por_texto(self: &Rc<Mapa>, k: &str, v: Valor) {
        let t = Texto::de(k);
        self.recebe(&v);
        self.m.borrow_mut().por_valida(Valor::Texto(t), v);
    }
    pub fn obter_texto(&self, k: &str) -> Option<Valor> {
        self.m.borrow().obter_ref(&Valor::Texto(Texto::de(k))).cloned()
    }
}

/// Erro G321 se `k` não pode ser chave de mapa.
pub fn validar_chave(k: &Valor) -> Res<()> {
    if eh_chave(k) {
        Ok(())
    } else {
        Err(falha_s(
            "G321",
            format!("{} não pode ser usado como chave de mapa.", crate::nomes::py_capitalize(&article(&type_name(k)))),
            "Use textos, números, booleanos ou nulo como chaves.",
        ))
    }
}

// ---------------------------------------------------------------- funções e registros

pub struct Celula {
    pub valor: RefCell<Valor>,
    pub gc: Rastro,
}

/// Variáveis globais de um módulo (ou do programa principal).
///
/// Acessadas a cada LOAD_GLOBAL/STORE_GLOBAL, por isso sem RefCell: a máquina virtual é de uma
/// thread só e nunca guarda referências para dentro do vetor enquanto executa outro código.
pub struct Globais {
    valores: std::cell::UnsafeCell<Vec<Valor>>,
    /// Endereço atual do vetor de valores (o código compilado lê as globais por ele).
    pub buf: Cell<*mut Valor>,
    pub indice: RefCell<Mapa_<String, usize>>,
    /// Nome como foi escrito na definição (para o REPL).
    pub nomes: RefCell<Vec<String>>,
}

impl Globais {
    pub fn novas() -> Rc<Globais> {
        Rc::new(Globais {
            valores: std::cell::UnsafeCell::new(Vec::new()),
            buf: Cell::new(std::ptr::null_mut()),
            indice: RefCell::new(novo_hashmap()),
            nomes: RefCell::new(Vec::new()),
        })
    }
    #[inline(always)]
    pub fn ler(&self, i: usize) -> Valor {
        // SAFETY: uma thread só; nenhuma referência ao vetor sobrevive a esta chamada.
        unsafe { (&*self.valores.get())[i].copia() }
    }
    #[inline(always)]
    pub fn eh_definida(&self, i: usize) -> bool {
        unsafe { !matches!((&*self.valores.get())[i], Valor::SemValor) }
    }
    #[inline(always)]
    pub fn gravar(&self, i: usize, v: Valor) {
        let antigo = unsafe { std::mem::replace(&mut (&mut *self.valores.get())[i], v) };
        if antigo.trivial() {
            std::mem::forget(antigo);
        } else {
            drop(antigo);
        }
    }
    pub fn len(&self) -> usize {
        unsafe { (&*self.valores.get()).len() }
    }
    pub fn slot(&self, chave: &str) -> usize {
        if let Some(&i) = self.indice.borrow().get(chave) {
            return i;
        }
        let i = self.len();
        unsafe {
            let vals = &mut *self.valores.get();
            vals.push(Valor::SemValor);
            self.buf.set(vals.as_mut_ptr());
        }
        self.nomes.borrow_mut().push(chave.to_string());
        self.indice.borrow_mut().insert(chave.to_string(), i);
        i
    }
    /// Posição da global, se ela já existir (sem criá-la).
    pub fn indice_de(&self, chave: &str) -> Option<usize> {
        self.indice.borrow().get(chave).copied()
    }
    pub fn obter(&self, chave: &str) -> Option<Valor> {
        let i = *self.indice.borrow().get(chave)?;
        let v = self.ler(i);
        if let Valor::SemValor = v {
            None
        } else {
            Some(v)
        }
    }
    pub fn definir(&self, chave: &str, v: Valor) {
        let i = self.slot(chave);
        self.gravar(i, v);
    }
    pub fn contem(&self, chave: &str) -> bool {
        self.obter(chave).is_some()
    }
    /// (chave canônica, valor) das globais definidas, na ordem de criação.
    pub fn definidas(&self) -> Vec<(String, Valor)> {
        let mut out = Vec::new();
        let idx = self.indice.borrow();
        let mut pares: Vec<(&String, &usize)> = idx.iter().collect();
        pares.sort_by_key(|(_, i)| **i);
        for (k, i) in pares {
            let v = self.ler(*i);
            if !matches!(v, Valor::SemValor) {
                out.push((k.clone(), v));
            }
        }
        out
    }
}

pub struct Closure {
    pub code: Rc<Codigo>,
    pub cells: Rc<[Rc<Celula>]>,
    pub globals: Rc<Globais>,
    /// Posições das globais e funções internas usadas pelo código (calculadas uma vez).
    pub lig: Rc<crate::bytecode::Ligacao>,
    pub gc: Rastro,
}

pub type FnNativa = dyn Fn(&mut crate::vm::Vm, &[Valor]) -> Res<Valor>;

pub struct Nativa {
    pub name: String,
    pub key: String,
    pub fun: Rc<FnNativa>,
    /// Para funções internas "puras" (não chamam código GALO nem mexem na pilha da VM): o
    /// ponteiro direto. A VM chama sem copiar os argumentos para fora da pilha.
    pub pura: Option<fn(&mut crate::vm::Vm, &[Valor]) -> Res<Valor>>,
    pub min_args: usize,
    pub max_args: Option<usize>,
    pub returns: Option<Vec<String>>,
    pub doc: String,
    pub signature: String,
}

pub struct Metodo {
    pub receptor: Valor,
    pub funcao: Valor,
    pub gc: Rastro,
}

pub struct TipoRegistro {
    /// Identificador único (nunca reaproveitado), usado pelo cache de campos da VM.
    pub id: u64,
    pub name: String,
    pub fields: Vec<String>,
    pub specs: Vec<Option<Spec>>,
    pub index: Mapa_<String, usize>,
    /// Nomes canônicos dos campos, na ordem.
    pub campos_canon: Vec<String>,
    pub ctor: Valor,
    /// chave canônica -> Closure (primeiro parâmetro: eu), na ordem da declaração
    pub methods: Vec<(String, Valor)>,
    pub gc: Rastro,
    /// Algum campo tem tipo anotado (gravar exige conferir; o código compilado usa a função de
    /// apoio).
    pub tem_tipos: u64,
}

/// Próximo identificador de tipo de registro (começa em 1: 0 marca cache vazio).
pub fn novo_id_tipo() -> u64 {
    thread_local! {
        static PROXIMO: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
    }
    PROXIMO.with(|p| {
        let v = p.get();
        p.set(v + 1);
        v
    })
}

impl TipoRegistro {
    pub fn metodo(&self, chave: &str) -> Option<&Valor> {
        self.methods.iter().find(|(k, _)| k == chave).map(|(_, v)| v)
    }
}

#[repr(C)]
pub struct Registro {
    pub tipo: Rc<TipoRegistro>,
    pub valores: RefCell<Vec<Valor>>,
    pub gc: Rastro,
}

pub struct Modulo {
    /// Identificador único (nunca reaproveitado), usado pelo cache da VM.
    pub id: u64,
    pub name: String,
    pub globals: Rc<Globais>,
    /// chave canônica -> nome exportado (na ordem)
    pub exports: Vec<(String, String)>,
    pub ready: Cell<bool>,
}

impl Modulo {
    pub fn exporta(&self, chave: &str) -> bool {
        self.exports.iter().any(|(k, _)| k == chave)
    }
}

pub type Getter = Rc<dyn Fn(&mut crate::vm::Vm) -> Res<Valor>>;
pub type Setter = Rc<dyn Fn(&mut crate::vm::Vm, Valor) -> Res<()>>;

/// Método de um objeto interno (ainda não ligado a uma instância).
pub struct MetodoNativo {
    pub nome: String,
    pub min_args: usize,
    pub max_args: Option<usize>,
    pub returns: Option<Vec<String>>,
    pub doc: String,
    pub f: Rc<dyn Fn(&mut crate::vm::Vm, &Rc<Objeto>, &[Valor]) -> Res<Valor>>,
}

/// Objeto fornecido pelo runtime (servidor web, banco de dados...). Expõe apenas métodos e
/// propriedades declarados.
pub struct Objeto {
    pub tipo: String,
    pub metodos: RefCell<Vec<(String, Rc<MetodoNativo>)>>,
    pub props: RefCell<Vec<(String, Getter)>>,
    pub setters: RefCell<Vec<(String, Setter)>>,
    pub dados: RefCell<Box<dyn Any>>,
}

impl Objeto {
    pub fn novo(tipo: &str, dados: Box<dyn Any>) -> Rc<Objeto> {
        Rc::new(Objeto {
            tipo: tipo.to_string(),
            metodos: RefCell::new(Vec::new()),
            props: RefCell::new(Vec::new()),
            setters: RefCell::new(Vec::new()),
            dados: RefCell::new(dados),
        })
    }
    pub fn prop_chave(&self, chave: &str) -> Option<Getter> {
        self.props.borrow().iter().find(|(k, _)| k == chave).map(|(_, v)| v.clone())
    }
    pub fn setter_chave(&self, chave: &str) -> Option<Setter> {
        self.setters.borrow().iter().find(|(k, _)| k == chave).map(|(_, v)| v.clone())
    }
    /// Nomes curtos dos métodos (para as sugestões de erro).
    pub fn nomes_metodos(&self) -> Vec<String> {
        self.metodos.borrow().iter().map(|(_, m)| m.nome.clone()).collect()
    }
}

/// O método `chave` de `obj`, já ligado ao objeto (como uma função interna comum).
pub fn metodo_ligado(obj: &Rc<Objeto>, chave: &str) -> Option<Valor> {
    let m = obj.metodos.borrow().iter().find(|(k, _)| k == chave).map(|(_, m)| m.clone())?;
    let alvo = obj.clone();
    let f = m.f.clone();
    let fun: Rc<FnNativa> = Rc::new(move |vm, args| f(vm, &alvo, args));
    let nome = format!("{}.{}", obj.tipo, m.nome);
    Some(Valor::Nativa(Rc::new(Nativa {
        key: canonico(&nome),
        name: nome,
        fun,
        pura: None,
        min_args: m.min_args,
        max_args: m.max_args,
        returns: m.returns.clone(),
        doc: m.doc.clone(),
        signature: format!("{}(...)", m.nome),
    })))
}

/// Registra um método num objeto interno (o nome mostrado é "Tipo.nome").
pub fn objeto_metodo(
    obj: &Rc<Objeto>,
    nome: &str,
    min_args: usize,
    max_args: Option<usize>,
    retorna: Option<&str>,
    doc: &str,
    f: impl Fn(&mut crate::vm::Vm, &Rc<Objeto>, &[Valor]) -> Res<Valor> + 'static,
) {
    let m = MetodoNativo {
        nome: nome.to_string(),
        min_args,
        max_args,
        returns: retorna.map(crate::stdlib::parse_returns).unwrap_or(None),
        doc: doc.to_string(),
        f: Rc::new(f),
    };
    obj.metodos.borrow_mut().push((canonico(nome), Rc::new(m)));
}

pub fn objeto_prop(obj: &Rc<Objeto>, nome: &str, g: impl Fn(&mut crate::vm::Vm) -> Res<Valor> + 'static) {
    obj.props.borrow_mut().push((canonico(nome), Rc::new(g)));
}

#[allow(dead_code)]
pub fn objeto_setter(obj: &Rc<Objeto>, nome: &str, s: impl Fn(&mut crate::vm::Vm, Valor) -> Res<()> + 'static) {
    obj.setters.borrow_mut().push((canonico(nome), Rc::new(s)));
}

// ---------------------------------------------------------------- iteradores (internos)

// `repr(C, u64)`: o código compilado (jit) lê e grava os campos de `Faixa` direto na caixa.
#[derive(Clone)]
#[repr(C, u64)]
pub enum Iterador {
    Faixa { atual: i64, fim: i64, passo: i64, acabou: bool },
    FaixaGrande { atual: BigInt, fim: BigInt, passo: BigInt },
    /// _float_range do Python: x = a + k * passo enquanto não passar de b (com tolerância).
    Geral { a: Valor, b: Valor, passo: Valor, k: i64, tolerancia: f64 },
    Itens { itens: Vec<Valor>, pos: usize },
    /// Lista: percorre o instantâneo compartilhado (ver `Itens`).
    Lista { itens: Rc<Vetor>, pos: usize },
    /// Lista com posição (`para cada i, x em lista`).
    ListaPares { itens: Rc<Vetor>, pos: usize },
    Pares { itens: Vec<(Valor, Valor)>, pos: usize },
}

// ---------------------------------------------------------------- o valor

// As variantes triviais (sem memória própria) vêm primeiro: `trivial()` vira uma comparação só.
//
// `repr(C, u8)`: o tipo fica no primeiro byte e o conteúdo de TODAS as variantes no oitavo (no
// layout padrão, o `bool` ia para o segundo byte). Assim os bytes 1..8 nunca têm dados, e o
// compilador copia um valor como tipo + 8 bytes, sem os movimentos sobrepostos de 15 bytes que
// impediam o processador de repassar uma gravação recente direto para a leitura seguinte
// (store-to-load forwarding) e travavam o laço da VM por ~10 ciclos a cada vez. Continua com 16
// bytes, e `Option<Valor>` também (o nicho do byte de tipo continua valendo).
#[repr(C, u64)]
pub enum Valor {
    Nulo,
    Bool(bool),
    Int(i64),
    Dec(f64),
    /// Parâmetro não informado / variável ainda sem valor.
    SemValor,
    Grande(Rc<BigInt>),
    Texto(Rc<Texto>),
    Lista(Rc<Lista>),
    Mapa(Rc<Mapa>),
    Funcao(Rc<Closure>),
    Nativa(Rc<Nativa>),
    Metodo(Rc<Metodo>),
    Tipo(Rc<TipoRegistro>),
    Registro(Rc<Registro>),
    Modulo(Rc<Modulo>),
    Objeto(Rc<Objeto>),
    /// Variável capturada (só aparece nas variáveis locais).
    Celula(Rc<Celula>),
    /// Iterador de `para`/`repita` (só aparece na pilha).
    Iter(Box<Iterador>),
}

impl Clone for Valor {
    /// Cópia rápida (triviais e referências comuns inline); o resto em `clone_raro`.
    #[inline(always)]
    fn clone(&self) -> Valor {
        self.copia()
    }
}

impl Valor {
    #[inline(never)]
    fn clone_raro(&self) -> Valor {
        match self {
            Valor::Nulo => Valor::Nulo,
            Valor::Bool(b) => Valor::Bool(*b),
            Valor::Int(i) => Valor::Int(*i),
            Valor::Dec(x) => Valor::Dec(*x),
            Valor::SemValor => Valor::SemValor,
            Valor::Grande(g) => Valor::Grande(g.clone()),
            Valor::Texto(t) => Valor::Texto(t.clone()),
            Valor::Lista(l) => Valor::Lista(l.clone()),
            Valor::Mapa(m) => Valor::Mapa(m.clone()),
            Valor::Funcao(f) => Valor::Funcao(f.clone()),
            Valor::Nativa(n) => Valor::Nativa(n.clone()),
            Valor::Metodo(m) => Valor::Metodo(m.clone()),
            Valor::Tipo(t) => Valor::Tipo(t.clone()),
            Valor::Registro(r) => Valor::Registro(r.clone()),
            Valor::Modulo(m) => Valor::Modulo(m.clone()),
            Valor::Objeto(o) => Valor::Objeto(o.clone()),
            Valor::Celula(c) => Valor::Celula(c.clone()),
            Valor::Iter(i) => Valor::Iter(i.clone()),
        }
    }
}

impl Valor {
    pub fn texto(s: impl Into<String>) -> Valor {
        Valor::Texto(Texto::novo(s.into()))
    }
    /// Texto de um caractere; os ASCII são compartilhados (percorrer textos não aloca).
    pub fn caractere(c: char) -> Valor {
        if c.is_ascii() {
            return Valor::Texto(Texto::caractere_ascii(c as u8));
        }
        Valor::Texto(Texto::novo(c.to_string()))
    }
    pub fn lista(itens: Vec<Valor>) -> Valor {
        Valor::lista_de(Vetor::Valores(itens))
    }
    /// Lista compacta quando os itens são todos inteiros, todos decimais ou todos booleanos.
    pub fn lista_compacta(itens: Vec<Valor>) -> Valor {
        Valor::lista_de(Vetor::compacto(itens))
    }
    pub fn lista_de(itens: Vetor) -> Valor {
        let rastrear = match &itens {
            Vetor::Valores(v) => v.iter().any(Valor::eh_conteiner),
            _ => false,
        };
        // os campos vão direto para a memória do Rc (montar a Lista antes e copiá-la inteira
        // fazia o processador esperar as gravações recentes: ver `Valor`)
        let mut l = Rc::<Lista>::new_uninit();
        let l = unsafe {
            let p = Rc::get_mut(&mut l).unwrap_unchecked().as_mut_ptr();
            std::ptr::addr_of_mut!((*p).itens).write(RefCell::new(Itens::de(itens)));
            std::ptr::addr_of_mut!((*p).gc).write(Rastro::novo());
            l.assume_init()
        };
        if rastrear {
            crate::coletor::rastrear_lista(&l);
        }
        Valor::Lista(l)
    }
    pub fn mapa(m: MapaInterno) -> Valor {
        let rastrear = m.iter().any(|(_, v)| v.eh_conteiner());
        let m = Rc::new(Mapa { m: RefCell::new(m), gc: Rastro::novo() });
        if rastrear {
            crate::coletor::rastrear_mapa(&m);
        }
        Valor::Mapa(m)
    }
    pub fn mapa_vazio() -> Valor {
        Valor::mapa(MapaInterno::default())
    }
    /// Mapa a partir de pares (texto, valor).
    pub fn mapa_de(pares: Vec<(&str, Valor)>) -> Valor {
        let mut m = MapaInterno::default();
        for (k, v) in pares {
            let t = Texto::de(k);
            m.por_valida(Valor::Texto(t), v);
        }
        Valor::mapa(m)
    }
    pub fn de_bigint(b: BigInt) -> Valor {
        match b.to_i64() {
            Some(i) => Valor::Int(i),
            None => Valor::Grande(Rc::new(b)),
        }
    }
    pub fn como_bigint(&self) -> Option<BigInt> {
        match self {
            Valor::Int(i) => Some(BigInt::from(*i)),
            Valor::Grande(g) => Some((**g).clone()),
            _ => None,
        }
    }
    pub fn eh_inteiro(&self) -> bool {
        matches!(self, Valor::Int(_) | Valor::Grande(_))
    }
    pub fn eh_numero(&self) -> bool {
        matches!(self, Valor::Int(_) | Valor::Grande(_) | Valor::Dec(_))
    }
    pub fn eh_nulo(&self) -> bool {
        matches!(self, Valor::Nulo)
    }
    pub fn como_texto(&self) -> Option<&str> {
        match self {
            Valor::Texto(t) => Some(&t.s),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- tipos

pub fn type_name(v: &Valor) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow::*;
    match v {
        Valor::Int(_) | Valor::Grande(_) => Borrowed("inteiro"),
        Valor::Texto(_) => Borrowed("texto"),
        Valor::Dec(_) => Borrowed("decimal"),
        Valor::Bool(_) => Borrowed("booleano"),
        Valor::Lista(_) => Borrowed("lista"),
        Valor::Nulo => Borrowed("nulo"),
        Valor::Mapa(_) => Borrowed("mapa"),
        Valor::Funcao(_) | Valor::Nativa(_) | Valor::Metodo(_) => Borrowed("função"),
        Valor::Registro(r) => Owned(r.tipo.name.clone()),
        Valor::Tipo(_) => Borrowed("tipo"),
        Valor::Modulo(_) => Borrowed("módulo"),
        Valor::Objeto(o) => Owned(o.tipo.clone()),
        _ => Borrowed("interno"),
    }
}

impl Valor {
    /// Valores sem memória própria (nada a contar nem liberar): copiar e sobrescrever são
    /// cópias de bits, sem passar pela contagem de referências.
    #[inline(always)]
    pub fn trivial(&self) -> bool {
        matches!(self, Valor::Nulo | Valor::Bool(_) | Valor::Int(_) | Valor::Dec(_) | Valor::SemValor)
    }

    /// Os valores que o coletor de ciclos acompanha (podem apontar de volta para quem os guarda).
    #[inline]
    pub fn eh_conteiner(&self) -> bool {
        matches!(
            self,
            Valor::Lista(_) | Valor::Mapa(_) | Valor::Registro(_) | Valor::Celula(_) | Valor::Funcao(_) | Valor::Metodo(_) | Valor::Tipo(_)
        )
    }

    /// O mesmo que `clone`, com caminho direto para os valores triviais e os mais comuns.
    #[inline(always)]
    pub fn copia(&self) -> Valor {
        if self.trivial() {
            // SAFETY: as variantes triviais não possuem nada (são Copy na prática).
            return unsafe { std::ptr::read(self) };
        }
        match self {
            Valor::Texto(t) => Valor::Texto(Rc::clone(t)),
            Valor::Lista(l) => Valor::Lista(Rc::clone(l)),
            Valor::Mapa(m) => Valor::Mapa(Rc::clone(m)),
            Valor::Funcao(f) => Valor::Funcao(Rc::clone(f)),
            Valor::Registro(r) => Valor::Registro(Rc::clone(r)),
            Valor::Nativa(n) => Valor::Nativa(Rc::clone(n)),
            _ => self.clone_raro(),
        }
    }
}

/// Libera um valor, sem passar pela rotina genérica quando ele é trivial.
#[inline(always)]
pub fn descartar(v: Valor) {
    if v.trivial() {
        std::mem::forget(v);
    } else {
        drop(v);
    }
}

/// `*destino = v`, sem a liberação do valor antigo quando ele é trivial.
#[inline(always)]
pub fn atribuir(destino: &mut Valor, v: Valor) {
    if destino.trivial() {
        // SAFETY: o valor antigo não possui nada que precise ser liberado.
        unsafe { std::ptr::write(destino, v) }
    } else {
        *destino = v;
    }
}

pub fn bit_de(v: &Valor) -> u16 {
    match v {
        Valor::Int(_) | Valor::Grande(_) => B_INTEIRO,
        Valor::Dec(_) => B_DECIMAL,
        Valor::Texto(_) => B_TEXTO,
        Valor::Bool(_) => B_BOOLEANO,
        Valor::Lista(_) => B_LISTA,
        Valor::Mapa(_) => B_MAPA,
        Valor::Nulo => B_NULO,
        Valor::Funcao(_) | Valor::Nativa(_) | Valor::Metodo(_) => B_FUNCAO,
        _ => 0,
    }
}

pub fn article(tname: &str) -> String {
    match tname {
        "inteiro" => "um inteiro".into(),
        "decimal" => "um decimal".into(),
        "texto" => "um texto".into(),
        "booleano" => "um booleano".into(),
        "lista" => "uma lista".into(),
        "mapa" => "um mapa".into(),
        "nulo" => "nulo".into(),
        "função" => "uma função".into(),
        "número" => "um número".into(),
        "tipo" => "um tipo de registro".into(),
        "módulo" => "um módulo".into(),
        _ => format!("um valor do tipo {}", tname),
    }
}

pub fn artigo_de(v: &Valor) -> String {
    article(&type_name(v))
}

/// ('inteiro', 'decimal', 'texto') -> 'um número ou um texto'.
pub fn describe_types(nomes: &[&str]) -> String {
    let mut ns: Vec<&str> = nomes.to_vec();
    if ns.contains(&"inteiro") && ns.contains(&"decimal") {
        let mut v = vec!["número"];
        v.extend(ns.iter().filter(|n| **n != "inteiro" && **n != "decimal"));
        ns = v;
    }
    let partes: Vec<String> = ns.iter().map(|n| article(n)).collect();
    match partes.len() {
        0 => "nada".into(),
        1 => partes[0].clone(),
        k => format!("{} ou {}", partes[..k - 1].join(", "), partes[k - 1]),
    }
}

/// ('inteiro', 'decimal') -> 'número' (sem artigos, para anotações de tipo).
pub fn describe_spec(nomes: &[String]) -> String {
    let mut ns: Vec<&str> = nomes.iter().map(|s| s.as_str()).collect();
    if ns.contains(&"inteiro") && ns.contains(&"decimal") {
        let mut v = vec!["número"];
        v.extend(ns.iter().filter(|n| **n != "inteiro" && **n != "decimal"));
        ns = v;
    }
    ns.join(" ou ")
}

/// Verifica se `v` pertence aos tipos de `spec`. Inteiros viram decimais quando só decimal é
/// aceito. Devolve o valor (possivelmente convertido) ou None.
/// O valor já é de um dos tipos da especificação (sem conversão)? Não aloca nada.
#[inline]
pub fn aceita(spec: &Spec, v: &Valor) -> bool {
    let b = bit_de(v);
    if b != 0 {
        return spec.mascara & b != 0;
    }
    match v {
        Valor::Registro(r) => spec.outros.iter().any(|o| *o == r.tipo.name),
        _ => !spec.outros.is_empty() && spec.outros.iter().any(|o| *o == *type_name(v)),
    }
}

pub fn coerce(v: Valor, spec: &Spec) -> Option<Valor> {
    let b = bit_de(&v);
    if b != 0 {
        if spec.mascara & b != 0 {
            return Some(v);
        }
    } else if !spec.outros.is_empty() {
        if let Valor::Registro(r) = &v {
            if spec.outros.iter().any(|o| *o == r.tipo.name) {
                return Some(v);
            }
        } else {
            let tn = type_name(&v);
            if spec.outros.iter().any(|o| *o == *tn) {
                return Some(v);
            }
        }
    }
    if spec.mascara & B_DECIMAL != 0 {
        match &v {
            Valor::Int(i) => return Some(Valor::Dec(num::i64_para_decimal(*i))),
            Valor::Grande(g) => return num::inteiro_para_decimal(g).map(Valor::Dec),
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------- exibição

pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '{' => out.push_str("\\{"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Forma usada por `mostre`, interpolação e texto(x).
pub fn display(v: &Valor) -> Res<String> {
    match v {
        Valor::Texto(t) => Ok(t.s.to_string()),
        _ => repr_value(v),
    }
}

pub fn repr_value(v: &Valor) -> Res<String> {
    let mut vistos: Vec<usize> = Vec::new();
    let mut out = String::new();
    repr_em(v, &mut vistos, &mut out, 0)?;
    Ok(out)
}

/// Forma literal de valores que não contêm coleções (nunca falha).
pub fn repr_simples(v: &Valor) -> String {
    repr_value(v).unwrap_or_else(|_| "<valor>".into())
}

pub const PROFUNDIDADE_MAXIMA: usize = 900;

pub fn falha_recursao() -> crate::erros::Falha {
    crate::erros::falha("G311", "Estouro de pilha: há estruturas ou chamadas aninhadas demais.")
}

fn repr_em(v: &Valor, vistos: &mut Vec<usize>, out: &mut String, prof: usize) -> Res<()> {
    if prof > PROFUNDIDADE_MAXIMA {
        return Err(falha_recursao());
    }
    match v {
        Valor::Bool(b) => out.push_str(if *b { "verdadeiro" } else { "falso" }),
        Valor::Int(i) => out.push_str(Texto::de_inteiro(*i).s.as_str()),
        Valor::Grande(g) => out.push_str(&g.to_string()),
        Valor::Texto(t) => out.push_str(&quote(&t.s)),
        Valor::Dec(x) => out.push_str(&num::fmt_decimal(*x)),
        Valor::Nulo => out.push_str("nulo"),
        Valor::Lista(l) => {
            let id = Rc::as_ptr(l) as usize;
            if vistos.contains(&id) {
                out.push_str("[...]");
                return Ok(());
            }
            vistos.push(id);
            out.push('[');
            let itens = l.itens.borrow().to_vec();
            for (i, x) in itens.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                repr_em(x, vistos, out, prof + 1)?;
            }
            out.push(']');
            vistos.pop();
        }
        Valor::Mapa(m) => {
            let id = Rc::as_ptr(m) as usize;
            if vistos.contains(&id) {
                out.push_str("{...}");
                return Ok(());
            }
            vistos.push(id);
            out.push('{');
            let itens = m.m.borrow().itens();
            for (i, (k, x)) in itens.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                repr_em(k, vistos, out, prof + 1)?;
                out.push_str(": ");
                repr_em(x, vistos, out, prof + 1)?;
            }
            out.push('}');
            vistos.pop();
        }
        Valor::Registro(r) => {
            let id = Rc::as_ptr(r) as usize;
            if vistos.contains(&id) {
                out.push_str(&r.tipo.name);
                out.push_str("(...)");
                return Ok(());
            }
            vistos.push(id);
            out.push_str(&r.tipo.name);
            out.push('(');
            let valores = r.valores.borrow().clone();
            for (i, (n, x)) in r.tipo.fields.iter().zip(valores.iter()).enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(n);
                out.push_str(": ");
                repr_em(x, vistos, out, prof + 1)?;
            }
            out.push(')');
            vistos.pop();
        }
        Valor::Funcao(f) => {
            out.push_str("<função ");
            out.push_str(&f.code.name);
            out.push('>');
        }
        Valor::Nativa(n) => {
            out.push_str("<função interna ");
            out.push_str(&n.name);
            out.push('>');
        }
        Valor::Metodo(m) => {
            out.push_str("<método ");
            out.push_str(&nome_da_funcao(&m.funcao));
            out.push('>');
        }
        Valor::Tipo(t) => {
            out.push_str("<registro ");
            out.push_str(&t.name);
            out.push('>');
        }
        Valor::Modulo(m) => {
            out.push_str("<módulo ");
            out.push_str(&m.name);
            out.push('>');
        }
        Valor::Objeto(o) => {
            out.push('<');
            out.push_str(&o.tipo);
            out.push('>');
        }
        _ => out.push_str("<valor interno>"),
    }
    Ok(())
}

pub fn nome_da_funcao(f: &Valor) -> String {
    match f {
        Valor::Funcao(c) => c.code.name.clone(),
        Valor::Nativa(n) => n.name.clone(),
        Valor::Metodo(m) => nome_da_funcao(&m.funcao),
        Valor::Tipo(t) => t.name.clone(),
        _ => "?".into(),
    }
}

// ---------------------------------------------------------------- igualdade

pub fn equals(a: &Valor, b: &Valor) -> Res<bool> {
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => return Ok(x == y),
        (Valor::Texto(x), Valor::Texto(y)) => return Ok(Rc::ptr_eq(x, y) || x.s == y.s),
        _ => {}
    }
    let mut vistos: Vec<(usize, usize)> = Vec::new();
    equals_em(a, b, &mut vistos, 0)
}

fn equals_em(a: &Valor, b: &Valor, vistos: &mut Vec<(usize, usize)>, prof: usize) -> Res<bool> {
    if prof > PROFUNDIDADE_MAXIMA {
        return Err(falha_recursao());
    }
    Ok(match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => x == y,
        (Valor::Texto(x), Valor::Texto(y)) => Rc::ptr_eq(x, y) || x.s == y.s,
        (Valor::Bool(x), Valor::Bool(y)) => x == y,
        (Valor::Nulo, Valor::Nulo) => true,
        (Valor::Dec(x), Valor::Dec(y)) => x == y,
        (Valor::Grande(x), Valor::Grande(y)) => x == y,
        (Valor::Int(_), Valor::Grande(_)) | (Valor::Grande(_), Valor::Int(_)) => false,
        (Valor::Int(i), Valor::Dec(x)) | (Valor::Dec(x), Valor::Int(i)) => {
            num::comparar_i64_decimal(*i, *x) == Some(std::cmp::Ordering::Equal)
        }
        (Valor::Grande(g), Valor::Dec(x)) | (Valor::Dec(x), Valor::Grande(g)) => {
            num::comparar_inteiro_decimal(g, *x) == Some(std::cmp::Ordering::Equal)
        }
        (Valor::Lista(x), Valor::Lista(y)) => {
            if Rc::ptr_eq(x, y) {
                return Ok(true);
            }
            let (ix, iy) = (x.itens.borrow().to_vec(), y.itens.borrow().to_vec());
            if ix.len() != iy.len() {
                return Ok(false);
            }
            let par = (Rc::as_ptr(x) as usize, Rc::as_ptr(y) as usize);
            if vistos.contains(&par) {
                return Ok(true);
            }
            vistos.push(par);
            for (p, q) in ix.iter().zip(iy.iter()) {
                if !equals_em(p, q, vistos, prof + 1)? {
                    return Ok(false);
                }
            }
            true
        }
        (Valor::Mapa(x), Valor::Mapa(y)) => {
            if Rc::ptr_eq(x, y) {
                return Ok(true);
            }
            if x.len() != y.len() {
                return Ok(false);
            }
            let par = (Rc::as_ptr(x) as usize, Rc::as_ptr(y) as usize);
            if vistos.contains(&par) {
                return Ok(true);
            }
            vistos.push(par);
            let itens = x.m.borrow().itens();
            for (k, v) in itens {
                match y.obter(&k) {
                    None => return Ok(false),
                    Some(o) => {
                        if !equals_em(&v, &o, vistos, prof + 1)? {
                            return Ok(false);
                        }
                    }
                }
            }
            true
        }
        (Valor::Registro(x), Valor::Registro(y)) => {
            if Rc::ptr_eq(x, y) {
                return Ok(true);
            }
            if !Rc::ptr_eq(&x.tipo, &y.tipo) {
                return Ok(false);
            }
            let par = (Rc::as_ptr(x) as usize, Rc::as_ptr(y) as usize);
            if vistos.contains(&par) {
                return Ok(true);
            }
            vistos.push(par);
            let (vx, vy) = (x.valores.borrow().clone(), y.valores.borrow().clone());
            for (p, q) in vx.iter().zip(vy.iter()) {
                if !equals_em(p, q, vistos, prof + 1)? {
                    return Ok(false);
                }
            }
            true
        }
        (Valor::Metodo(x), Valor::Metodo(y)) => mesmo_objeto(&x.receptor, &y.receptor) && mesmo_objeto(&x.funcao, &y.funcao),
        (Valor::Funcao(x), Valor::Funcao(y)) => Rc::ptr_eq(x, y),
        (Valor::Nativa(x), Valor::Nativa(y)) => Rc::ptr_eq(x, y),
        (Valor::Tipo(x), Valor::Tipo(y)) => Rc::ptr_eq(x, y),
        (Valor::Modulo(x), Valor::Modulo(y)) => Rc::ptr_eq(x, y),
        (Valor::Objeto(x), Valor::Objeto(y)) => Rc::ptr_eq(x, y),
        _ => false,
    })
}

/// Identidade (`is` do Python).
pub fn mesmo_objeto(a: &Valor, b: &Valor) -> bool {
    match (a, b) {
        (Valor::Nulo, Valor::Nulo) => true,
        (Valor::Bool(x), Valor::Bool(y)) => x == y,
        (Valor::Int(x), Valor::Int(y)) => x == y,
        (Valor::Dec(x), Valor::Dec(y)) => x.to_bits() == y.to_bits(),
        (Valor::Grande(x), Valor::Grande(y)) => Rc::ptr_eq(x, y),
        (Valor::Texto(x), Valor::Texto(y)) => Rc::ptr_eq(x, y),
        (Valor::Lista(x), Valor::Lista(y)) => Rc::ptr_eq(x, y),
        (Valor::Mapa(x), Valor::Mapa(y)) => Rc::ptr_eq(x, y),
        (Valor::Funcao(x), Valor::Funcao(y)) => Rc::ptr_eq(x, y),
        (Valor::Nativa(x), Valor::Nativa(y)) => Rc::ptr_eq(x, y),
        (Valor::Metodo(x), Valor::Metodo(y)) => Rc::ptr_eq(x, y),
        (Valor::Tipo(x), Valor::Tipo(y)) => Rc::ptr_eq(x, y),
        (Valor::Registro(x), Valor::Registro(y)) => Rc::ptr_eq(x, y),
        (Valor::Modulo(x), Valor::Modulo(y)) => Rc::ptr_eq(x, y),
        (Valor::Objeto(x), Valor::Objeto(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}
