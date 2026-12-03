//! Coletor de ciclos.
//!
//! Os valores da GALO são liberados por contagem de referências (Rc): assim que ninguém mais
//! usa uma lista, ela é liberada na hora. Ciclos (uma lista que contém a si mesma, uma função
//! que captura a variável onde ela mesma está guardada, um registro que aponta para outro que
//! aponta de volta) nunca chegam a zero, e um servidor rodando por dias acumularia memória.
//!
//! O coletor faz o mesmo que o do Python (exclusão por tentativa): de tempos em tempos, para
//! cada contêiner rastreado calcula quantas referências vêm de FORA do conjunto de contêineres
//! (contagem total menos as referências internas). Quem tem referência externa está vivo, e
//! tudo o que ele alcança também; o resto é lixo em ciclo, que é desfeito esvaziando os
//! contêineres. Roda só em pontos seguros da máquina virtual (laços e chamadas).

use crate::valores::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

enum Rastreado {
    Lista(Weak<Lista>),
    Mapa(Weak<Mapa>),
    Registro(Weak<Registro>),
    Celula(Weak<Celula>),
    Funcao(Weak<Closure>),
    Metodo(Weak<Metodo>),
    Tipo(Weak<TipoRegistro>),
}

enum Vivo {
    Lista(Rc<Lista>),
    Mapa(Rc<Mapa>),
    Registro(Rc<Registro>),
    Celula(Rc<Celula>),
    Funcao(Rc<Closure>),
    Metodo(Rc<Metodo>),
    Tipo(Rc<TipoRegistro>),
}

const LIMIAR_PADRAO: usize = 20_000;

/// Limiar mínimo de alocações entre coletas (GALO_COLETOR_LIMIAR muda, para testes).
fn limiar_minimo() -> usize {
    thread_local! {
        static L: usize = std::env::var("GALO_COLETOR_LIMIAR").ok().and_then(|v| v.parse().ok()).unwrap_or(LIMIAR_PADRAO);
    }
    L.with(|l| *l)
}

thread_local! {
    static REGISTRO: RefCell<Vec<Rastreado>> = const { RefCell::new(Vec::new()) };
    static DESDE_ULTIMA: Cell<usize> = const { Cell::new(0) };
    static LIMIAR: Cell<usize> = Cell::new(limiar_minimo());
    static PENDENTE: Cell<bool> = const { Cell::new(false) };
    static DESLIGADO: Cell<bool> = const { Cell::new(false) };
}

#[inline]
fn registrar(r: Rastreado) {
    REGISTRO.with(|reg| reg.borrow_mut().push(r));
    DESDE_ULTIMA.with(|d| {
        let n = d.get() + 1;
        d.set(n);
        if n >= LIMIAR.with(|l| l.get()) {
            PENDENTE.with(|p| p.set(true));
            crate::interrupcao::chamar_atencao();
        }
    });
}

pub fn rastrear_lista(l: &Rc<Lista>) {
    registrar(Rastreado::Lista(Rc::downgrade(l)));
}
pub fn rastrear_mapa(m: &Rc<Mapa>) {
    registrar(Rastreado::Mapa(Rc::downgrade(m)));
}
pub fn rastrear_registro(r: &Rc<Registro>) {
    registrar(Rastreado::Registro(Rc::downgrade(r)));
}
pub fn rastrear_celula(c: &Rc<Celula>) {
    registrar(Rastreado::Celula(Rc::downgrade(c)));
}
pub fn rastrear_funcao(f: &Rc<Closure>) {
    registrar(Rastreado::Funcao(Rc::downgrade(f)));
}
pub fn rastrear_metodo(m: &Rc<Metodo>) {
    registrar(Rastreado::Metodo(Rc::downgrade(m)));
}
pub fn rastrear_tipo(t: &Rc<TipoRegistro>) {
    registrar(Rastreado::Tipo(Rc::downgrade(t)));
}

/// Há uma coleta pendente? (conferido pela máquina virtual em pontos seguros)
#[inline(always)]
pub fn pendente() -> bool {
    PENDENTE.with(|p| p.get())
}

impl Vivo {
    fn ptr(&self) -> usize {
        match self {
            Vivo::Lista(x) => Rc::as_ptr(x) as *const u8 as usize,
            Vivo::Mapa(x) => Rc::as_ptr(x) as *const u8 as usize,
            Vivo::Registro(x) => Rc::as_ptr(x) as *const u8 as usize,
            Vivo::Celula(x) => Rc::as_ptr(x) as *const u8 as usize,
            Vivo::Funcao(x) => Rc::as_ptr(x) as *const u8 as usize,
            Vivo::Metodo(x) => Rc::as_ptr(x) as *const u8 as usize,
            Vivo::Tipo(x) => Rc::as_ptr(x) as *const u8 as usize,
        }
    }
    fn fortes(&self) -> usize {
        match self {
            Vivo::Lista(x) => Rc::strong_count(x),
            Vivo::Mapa(x) => Rc::strong_count(x),
            Vivo::Registro(x) => Rc::strong_count(x),
            Vivo::Celula(x) => Rc::strong_count(x),
            Vivo::Funcao(x) => Rc::strong_count(x),
            Vivo::Metodo(x) => Rc::strong_count(x),
            Vivo::Tipo(x) => Rc::strong_count(x),
        }
    }
    /// Chama `f` com o endereço de cada contêiner referenciado diretamente. Devolve false se
    /// não foi possível olhar o conteúdo (emprestado no momento): o objeto fica vivo.
    fn filhos(&self, f: &mut dyn FnMut(usize)) -> bool {
        fn valor(v: &Valor, f: &mut dyn FnMut(usize)) {
            match v {
                Valor::Lista(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                Valor::Mapa(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                Valor::Registro(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                Valor::Celula(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                Valor::Funcao(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                Valor::Metodo(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                Valor::Tipo(x) => f(Rc::as_ptr(x) as *const u8 as usize),
                _ => {}
            }
        }
        match self {
            Vivo::Lista(l) => match l.itens.try_borrow() {
                // um 'para cada' ainda percorre estes itens: as referências deles também são do
                // laço, e não só da lista; fica vivo, como quando o conteúdo está emprestado
                Ok(itens) if itens.compartilhado() => false,
                Ok(itens) => {
                    for v in itens.iter() {
                        valor(v, f);
                    }
                    true
                }
                Err(_) => false,
            },
            Vivo::Mapa(m) => match m.m.try_borrow() {
                Ok(mm) => {
                    for (_, v) in mm.iter() {
                        valor(v, f);
                    }
                    true
                }
                Err(_) => false,
            },
            Vivo::Registro(r) => {
                f(Rc::as_ptr(&r.tipo) as *const u8 as usize);
                match r.valores.try_borrow() {
                    Ok(vs) => {
                        for v in vs.iter() {
                            valor(v, f);
                        }
                        true
                    }
                    Err(_) => false,
                }
            }
            Vivo::Celula(c) => match c.valor.try_borrow() {
                Ok(v) => {
                    valor(&v, f);
                    true
                }
                Err(_) => false,
            },
            Vivo::Funcao(c) => {
                for cel in c.cells.iter() {
                    f(Rc::as_ptr(cel) as *const u8 as usize);
                }
                true
            }
            Vivo::Metodo(m) => {
                valor(&m.receptor, f);
                valor(&m.funcao, f);
                true
            }
            Vivo::Tipo(t) => {
                valor(&t.ctor, f);
                for (_, m) in &t.methods {
                    valor(m, f);
                }
                true
            }
        }
    }
    /// Desfaz o ciclo esvaziando o contêiner; devolve o conteúdo para ser liberado depois.
    fn esvaziar(&self, lixo: &mut Vec<Valor>) {
        match self {
            Vivo::Lista(l) => {
                if let Ok(mut itens) = l.itens.try_borrow_mut() {
                    lixo.extend(std::mem::take(&mut **itens));
                }
            }
            Vivo::Mapa(m) => {
                if let Ok(mut mm) = m.m.try_borrow_mut() {
                    let antigo = std::mem::take(&mut *mm);
                    for (k, v) in antigo.iter() {
                        lixo.push(k.clone());
                        lixo.push(v.clone());
                    }
                    drop(antigo);
                }
            }
            Vivo::Registro(r) => {
                if let Ok(mut vs) = r.valores.try_borrow_mut() {
                    for v in vs.iter_mut() {
                        lixo.push(std::mem::replace(v, Valor::Nulo));
                    }
                }
            }
            Vivo::Celula(c) => {
                if let Ok(mut v) = c.valor.try_borrow_mut() {
                    lixo.push(std::mem::replace(&mut *v, Valor::Nulo));
                }
            }
            Vivo::Funcao(_) | Vivo::Metodo(_) | Vivo::Tipo(_) => {}
        }
    }
}

/// Recolhe os ciclos inalcançáveis. Devolve quantos contêineres foram desfeitos.
pub fn coletar() -> usize {
    PENDENTE.with(|p| p.set(false));
    DESDE_ULTIMA.with(|d| d.set(0));
    if DESLIGADO.with(|d| d.get()) {
        return 0;
    }
    // 1. objetos ainda vivos (e limpeza do registro)
    let antigos = REGISTRO.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let mut vivos: Vec<Vivo> = Vec::with_capacity(antigos.len());
    let mut novo_registro: Vec<Rastreado> = Vec::with_capacity(antigos.len());
    for r in antigos {
        let v = match &r {
            Rastreado::Lista(w) => w.upgrade().map(Vivo::Lista),
            Rastreado::Mapa(w) => w.upgrade().map(Vivo::Mapa),
            Rastreado::Registro(w) => w.upgrade().map(Vivo::Registro),
            Rastreado::Celula(w) => w.upgrade().map(Vivo::Celula),
            Rastreado::Funcao(w) => w.upgrade().map(Vivo::Funcao),
            Rastreado::Metodo(w) => w.upgrade().map(Vivo::Metodo),
            Rastreado::Tipo(w) => w.upgrade().map(Vivo::Tipo),
        };
        if let Some(v) = v {
            vivos.push(v);
            novo_registro.push(r);
        }
    }
    let n = vivos.len();
    let mut indice: HashMap<usize, usize> = HashMap::with_capacity(n);
    for (i, v) in vivos.iter().enumerate() {
        indice.insert(v.ptr(), i);
    }
    // 2. referências externas = total - (1 nossa) - internas
    let mut refs: Vec<isize> = vivos.iter().map(|v| v.fortes() as isize - 1).collect();
    let mut bloqueado = vec![false; n];
    for (i, v) in vivos.iter().enumerate() {
        let ok = v.filhos(&mut |p| {
            if let Some(&j) = indice.get(&p) {
                refs[j] -= 1;
            }
        });
        if !ok {
            bloqueado[i] = true;
        }
    }
    // 3. marca tudo o que é alcançável a partir de quem tem referência externa
    let mut alcancavel = vec![false; n];
    let mut fila: Vec<usize> = (0..n).filter(|&i| refs[i] > 0 || bloqueado[i]).collect();
    for &i in &fila {
        alcancavel[i] = true;
    }
    while let Some(i) = fila.pop() {
        vivos[i].filhos(&mut |p| {
            if let Some(&j) = indice.get(&p) {
                if !alcancavel[j] {
                    alcancavel[j] = true;
                    fila.push(j);
                }
            }
        });
    }
    // 4. desfaz os ciclos inalcançáveis
    let mut lixo: Vec<Valor> = Vec::new();
    let mut desfeitos = 0;
    for (i, v) in vivos.iter().enumerate() {
        if !alcancavel[i] {
            v.esvaziar(&mut lixo);
            desfeitos += 1;
        }
    }
    REGISTRO.with(|r| {
        let mut reg = r.borrow_mut();
        let recentes = std::mem::take(&mut *reg);
        *reg = novo_registro;
        reg.extend(recentes);
    });
    drop(vivos);
    drop(lixo);
    let restantes = REGISTRO.with(|r| r.borrow().len());
    let minimo = limiar_minimo();
    LIMIAR.with(|l| l.set(if minimo < LIMIAR_PADRAO { minimo } else { minimo.max(restantes) }));
    desfeitos
}

#[allow(dead_code)]
pub fn desligar(sim: bool) {
    DESLIGADO.with(|d| d.set(sim));
}
