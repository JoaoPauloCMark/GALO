//! Alocador global: o do sistema, mais um alocador próprio de blocos pequenos na thread da VM.
//!
//! A VM cria e libera objetos pequenos sem parar (cada texto, lista, mapa, quadro de função), e
//! muitas vezes em rajadas: monta uma árvore inteira ou divide um texto em 300 mil palavras e
//! depois solta tudo. O malloc do sistema guarda poucos blocos livres por tamanho (7 no glibc) e
//! cai no caminho lento (~150–200 instruções por chamada) nessas rajadas.
//!
//! Na thread da VM, como faz o pymalloc do Python, blocos de até 4 KiB são arredondados para
//! algumas classes de tamanho e saem de *lâminas* de 1 MiB pedidas ao sistema, cortadas em
//! sequência (um ponteiro que avança). Um bloco liberado vai para a lista de livres da sua classe
//! e é o primeiro a ser reaproveitado. A memória das lâminas não volta ao sistema: o pico de
//! objetos pequenos fica reservado para o próximo pico (o glibc também quase nunca devolve).
//!
//! Nas outras threads (servidor web), blocos pequenos vêm do sistema, já com o tamanho da classe:
//! assim um bloco do sistema liberado na thread da VM cabe na lista de livres da classe. Um bloco
//! de lâmina liberado em outra thread (um texto montado pela VM e enviado para a thread da
//! conexão, por exemplo) não pode ir para o sistema: vai para uma pilha de *órfãos*, que a thread
//! da VM recolhe para as suas listas.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, UnsafeCell};
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::Mutex;

/// Até 256 bytes, classes próximas (objetos da VM); depois, duas por potência de 2 (textos,
/// vetores e inteiros grandes de tamanho médio).
const CLASSES: [usize; NC] = [16, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 3072, 4096];
const NC: usize = 16;
const MAIOR: usize = 4096;
const ALINHAMENTO: usize = 16;
const LAMINA: usize = 1 << 20;
/// No máximo 16384 lâminas (16 GiB de objetos pequenos); depois disso, blocos novos vêm do sistema.
const MAX_LAMINAS: usize = 16384;

struct Listas {
    topo: [*mut u8; NC],
    /// Próximo byte livre da lâmina atual e o fim dela.
    livre: *mut u8,
    fim: *mut u8,
}

thread_local! {
    static ATIVO: Cell<bool> = const { Cell::new(false) };
    static LISTAS: UnsafeCell<Listas> = const {
        UnsafeCell::new(Listas { topo: [ptr::null_mut(); NC], livre: ptr::null_mut(), fim: ptr::null_mut() })
    };
}

/// Começo de cada lâmina, para outra thread reconhecer um bloco dela. Só a thread da VM
/// acrescenta (com a trava); as outras só leem (com a trava), e só para endereços entre o menor
/// e o maior de todas as lâminas.
struct Laminas {
    inicios: [usize; MAX_LAMINAS],
    n: usize,
}
static LAMINAS: Mutex<Laminas> = Mutex::new(Laminas { inicios: [0; MAX_LAMINAS], n: 0 });
static MENOR: AtomicUsize = AtomicUsize::new(usize::MAX);
static MAIOR_FIM: AtomicUsize = AtomicUsize::new(0);
/// Pilha (sem trava) de blocos de lâmina liberados em outras threads. Cada bloco guarda, no
/// começo, o endereço do próximo e, logo depois, a sua classe.
static ORFAOS: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());

/// Liga o alocador de blocos pequenos na thread atual (a da VM; ela vive até o fim do processo).
pub fn ativar_nesta_thread() {
    ATIVO.with(|a| a.set(true));
}

#[inline(always)]
fn classe(tamanho: usize) -> usize {
    if tamanho <= 64 {
        (tamanho.max(1) + 15) / 16 - 1
    } else if tamanho <= 96 {
        4
    } else if tamanho <= 128 {
        5
    } else if tamanho <= 192 {
        6
    } else if tamanho <= 256 {
        7
    } else {
        classe_media(tamanho)
    }
}

/// Classe de 257 a 4096 bytes (fora do caminho embutido em cada alocação).
#[inline(never)]
fn classe_media(tamanho: usize) -> usize {
    // 2^p >= tamanho (p de 9 a 12); a classe é 1,5 × 2^(p-1) ou 2^p
    let p = (usize::BITS - (tamanho - 1).leading_zeros()) as usize;
    let meio = 1usize << (p - 1);
    if tamanho <= meio + meio / 2 {
        8 + 2 * (p - 9)
    } else {
        9 + 2 * (p - 9)
    }
}

#[inline(always)]
fn pequeno(tamanho: usize, alinhamento: usize) -> bool {
    tamanho <= MAIOR && alinhamento <= ALINHAMENTO
}

/// O bloco `p` (pequeno) é de alguma lâmina?
fn de_lamina(p: *mut u8) -> bool {
    let a = p as usize;
    if a < MENOR.load(Ordering::Acquire) || a >= MAIOR_FIM.load(Ordering::Acquire) {
        return false;
    }
    let l = LAMINAS.lock().unwrap_or_else(|e| e.into_inner());
    l.inicios[..l.n].iter().any(|&i| a >= i && a < i + LAMINA)
}

/// Caminho lento da thread da VM: recolhe os órfãos ou corta o bloco de uma lâmina.
#[cold]
#[inline(never)]
unsafe fn repor(ls: &mut Listas, c: usize) -> *mut u8 {
    if !ORFAOS.load(Ordering::Relaxed).is_null() {
        let mut p = ORFAOS.swap(ptr::null_mut(), Ordering::Acquire);
        while !p.is_null() {
            let prox = *(p as *mut *mut u8);
            let k = *(p.add(8) as *mut usize);
            *(p as *mut *mut u8) = ls.topo[k];
            ls.topo[k] = p;
            p = prox;
        }
        let p = ls.topo[c];
        if !p.is_null() {
            ls.topo[c] = *(p as *mut *mut u8);
            return p;
        }
    }
    let t = CLASSES[c];
    if (ls.fim as usize) - (ls.livre as usize) < t {
        // lâmina nova (o resto da atual, menor que um bloco desta classe, vai para as listas)
        let mut resto = (ls.fim as usize) - (ls.livre as usize);
        while resto >= 16 {
            let k = (0..NC).rev().find(|&k| CLASSES[k] <= resto).unwrap_or(0);
            let b = ls.livre;
            ls.livre = b.add(CLASSES[k]);
            resto -= CLASSES[k];
            *(b as *mut *mut u8) = ls.topo[k];
            ls.topo[k] = b;
        }
        let mut l = LAMINAS.lock().unwrap_or_else(|e| e.into_inner());
        if l.n == MAX_LAMINAS {
            drop(l);
            return System.alloc(Layout::from_size_align_unchecked(t, ALINHAMENTO));
        }
        let nova = System.alloc(Layout::from_size_align_unchecked(LAMINA, ALINHAMENTO));
        if nova.is_null() {
            drop(l);
            return System.alloc(Layout::from_size_align_unchecked(t, ALINHAMENTO));
        }
        let n = l.n;
        l.inicios[n] = nova as usize;
        l.n = n + 1;
        MENOR.fetch_min(nova as usize, Ordering::Release);
        MAIOR_FIM.fetch_max(nova as usize + LAMINA, Ordering::Release);
        drop(l);
        ls.livre = nova;
        ls.fim = nova.add(LAMINA);
    }
    let p = ls.livre;
    ls.livre = p.add(t);
    p
}

pub struct Alocador;

unsafe impl GlobalAlloc for Alocador {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !pequeno(l.size(), l.align()) {
            return System.alloc(l);
        }
        let c = classe(l.size());
        if ATIVO.with(|a| a.get()) {
            return LISTAS.with(|listas| {
                // SAFETY: só esta thread mexe nas suas listas; `repor` só chama o sistema
                let ls = &mut *listas.get();
                let p = ls.topo[c];
                if !p.is_null() {
                    ls.topo[c] = *(p as *mut *mut u8);
                    p
                } else {
                    repor(ls, c)
                }
            });
        }
        System.alloc(Layout::from_size_align_unchecked(CLASSES[c], ALINHAMENTO))
    }

    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if !pequeno(l.size(), l.align()) {
            return System.dealloc(p, l);
        }
        let c = classe(l.size());
        if ATIVO.with(|a| a.get()) {
            LISTAS.with(|listas| {
                // o bloco livre guarda, no começo, o endereço do próximo da lista
                let ls = &mut *listas.get();
                *(p as *mut *mut u8) = ls.topo[c];
                ls.topo[c] = p;
            });
            return;
        }
        if de_lamina(p) {
            // bloco da VM liberado aqui: vai para os órfãos, que a VM recolhe
            *(p.add(8) as *mut usize) = c;
            let mut topo = ORFAOS.load(Ordering::Relaxed);
            loop {
                *(p as *mut *mut u8) = topo;
                match ORFAOS.compare_exchange_weak(topo, p, Ordering::Release, Ordering::Relaxed) {
                    Ok(_) => break,
                    Err(t) => topo = t,
                }
            }
            return;
        }
        System.dealloc(p, Layout::from_size_align_unchecked(CLASSES[c], ALINHAMENTO))
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if !pequeno(l.size(), l.align()) {
            return System.alloc_zeroed(l);
        }
        let p = self.alloc(l);
        if !p.is_null() {
            ptr::write_bytes(p, 0, l.size());
        }
        p
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, novo: usize) -> *mut u8 {
        let antes = pequeno(l.size(), l.align());
        let depois = pequeno(novo, l.align());
        if !antes && !depois {
            return System.realloc(p, l, novo);
        }
        if antes && depois && classe(l.size()) == classe(novo) {
            return p; // o bloco já tem o tamanho da classe
        }
        let q = self.alloc(Layout::from_size_align_unchecked(novo, l.align()));
        if !q.is_null() {
            ptr::copy_nonoverlapping(p, q, l.size().min(novo));
            self.dealloc(p, l);
        }
        q
    }
}
