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
//!
//! É geracional, como o do Python: os contêineres novos ficam no registro dos jovens, e a coleta
//! comum olha só para eles; quem sobrevive vai para o registro dos velhos, que só é percorrido de
//! novo (coleta completa) quando dobra de tamanho. Uma referência de um velho para um jovem conta
//! como externa (o velho não está no conjunto analisado), então o jovem nunca é desfeito por
//! engano; um ciclo que passe por velhos espera a próxima coleta completa.

use crate::valores::*;
use std::cell::{Cell, UnsafeCell};
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Tipo {
    Lista,
    Mapa,
    Registro,
    Celula,
    Funcao,
    Metodo,
    Tipo,
}

/// Um contêiner no registro: o endereço do objeto dentro do seu `Rc`. Não conta como referência:
/// o objeto sai do registro ao ser liberado (o `Drop` dele chama `remover`), então todo endereço
/// aqui é de um objeto vivo.
#[derive(Clone, Copy)]
struct Entrada {
    tipo: Tipo,
    p: *const (),
}

/// Os velhos ficam no começo do vetor (`e[..velhos]`), os jovens depois. Cada objeto guarda a
/// sua posição + 1 no campo `gc`, para sair em tempo constante.
struct Registro_ {
    e: Vec<Entrada>,
    velhos: usize,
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
    // UnsafeCell: só `registrar`, `remover` e `coletar` mexem, sem chamar código de fora no meio
    static REGISTRO: UnsafeCell<Registro_> = const { UnsafeCell::new(Registro_ { e: Vec::new(), velhos: 0 }) };
    static VELHOS_NA_ULTIMA_COMPLETA: Cell<usize> = const { Cell::new(0) };
    static LIMIAR: Cell<usize> = Cell::new(limiar_minimo());
    static PENDENTE: Cell<bool> = const { Cell::new(false) };
    static DESLIGADO: Cell<bool> = const { Cell::new(false) };
}

/// O campo `gc` do objeto de uma entrada.
///
/// SAFETY: o objeto de toda entrada do registro está vivo.
#[inline(always)]
unsafe fn rastro<'a>(e: Entrada) -> &'a Rastro {
    match e.tipo {
        Tipo::Lista => &(*(e.p as *const Lista)).gc,
        Tipo::Mapa => &(*(e.p as *const Mapa)).gc,
        Tipo::Registro => &(*(e.p as *const Registro)).gc,
        Tipo::Celula => &(*(e.p as *const Celula)).gc,
        Tipo::Funcao => &(*(e.p as *const Closure)).gc,
        Tipo::Metodo => &(*(e.p as *const Metodo)).gc,
        Tipo::Tipo => &(*(e.p as *const TipoRegistro)).gc,
    }
}

#[inline]
fn registrar(tipo: Tipo, p: *const (), gc: &Rastro) {
    let _ = REGISTRO.try_with(|r| {
        // SAFETY: nada aqui chama de volta o registro
        let r = unsafe { &mut *r.get() };
        r.e.push(Entrada { tipo, p });
        gc.set(r.e.len() as u32);
        // conta os jovens vivos (os que já foram liberados saíram do registro)
        if r.e.len() - r.velhos == LIMIAR.with(|l| l.get()) {
            PENDENTE.with(|p| p.set(true));
            crate::interrupcao::chamar_atencao();
        }
    });
}

/// Tira do registro o objeto na posição `s` (o `gc` dele), que está sendo liberado.
#[inline]
pub fn remover(s: u32) {
    let _ = REGISTRO.try_with(|r| {
        // SAFETY: nada aqui chama de volta o registro; as entradas movidas são de objetos vivos
        unsafe {
            let r = &mut *r.get();
            let i = s as usize - 1;
            let ultimo = r.e.len() - 1;
            let mut mover = |de: usize, para: usize| {
                let e = *r.e.get_unchecked(de);
                *r.e.get_unchecked_mut(para) = e;
                rastro(e).set(para as u32 + 1);
            };
            if i < r.velhos {
                // velho: o último velho ocupa o lugar, e o último jovem o do último velho
                let uv = r.velhos - 1;
                if i != uv {
                    mover(uv, i);
                }
                if uv != ultimo {
                    mover(ultimo, uv);
                }
                r.velhos -= 1;
            } else if i != ultimo {
                mover(ultimo, i);
            }
            r.e.set_len(ultimo);
        }
    });
}

pub fn rastrear_lista(l: &Rc<Lista>) {
    registrar(Tipo::Lista, Rc::as_ptr(l) as *const (), &l.gc);
}
pub fn rastrear_mapa(m: &Rc<Mapa>) {
    registrar(Tipo::Mapa, Rc::as_ptr(m) as *const (), &m.gc);
}
pub fn rastrear_registro(r: &Rc<Registro>) {
    registrar(Tipo::Registro, Rc::as_ptr(r) as *const (), &r.gc);
}
pub fn rastrear_celula(c: &Rc<Celula>) {
    registrar(Tipo::Celula, Rc::as_ptr(c) as *const (), &c.gc);
}
pub fn rastrear_funcao(f: &Rc<Closure>) {
    registrar(Tipo::Funcao, Rc::as_ptr(f) as *const (), &f.gc);
}
pub fn rastrear_metodo(m: &Rc<Metodo>) {
    registrar(Tipo::Metodo, Rc::as_ptr(m) as *const (), &m.gc);
}
pub fn rastrear_tipo(t: &Rc<TipoRegistro>) {
    registrar(Tipo::Tipo, Rc::as_ptr(t) as *const (), &t.gc);
}

/// Uma referência forte ao objeto de uma entrada.
///
/// SAFETY: `e.p` veio de `Rc::as_ptr` de um objeto vivo.
unsafe fn segurar(e: Entrada) -> Vivo {
    unsafe fn rc<T>(p: *const ()) -> Rc<T> {
        let p = p as *const T;
        Rc::increment_strong_count(p);
        Rc::from_raw(p)
    }
    match e.tipo {
        Tipo::Lista => Vivo::Lista(rc(e.p)),
        Tipo::Mapa => Vivo::Mapa(rc(e.p)),
        Tipo::Registro => Vivo::Registro(rc(e.p)),
        Tipo::Celula => Vivo::Celula(rc(e.p)),
        Tipo::Funcao => Vivo::Funcao(rc(e.p)),
        Tipo::Metodo => Vivo::Metodo(rc(e.p)),
        Tipo::Tipo => Vivo::Tipo(rc(e.p)),
    }
}

/// Há uma coleta pendente? (conferido pela máquina virtual em pontos seguros)
#[inline(always)]
pub fn pendente() -> bool {
    PENDENTE.with(|p| p.get())
}

impl Vivo {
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
    /// Chama `f` com a posição no registro (`gc`, 0 se fora dele) de cada contêiner referenciado
    /// diretamente. Devolve false se não foi possível olhar o conteúdo (emprestado no momento): o
    /// objeto fica vivo.
    fn filhos(&self, f: &mut dyn FnMut(u32)) -> bool {
        fn valor(v: &Valor, f: &mut dyn FnMut(u32)) {
            match v {
                Valor::Lista(x) => f(x.gc.get()),
                Valor::Mapa(x) => f(x.gc.get()),
                Valor::Registro(x) => f(x.gc.get()),
                Valor::Celula(x) => f(x.gc.get()),
                Valor::Funcao(x) => f(x.gc.get()),
                Valor::Metodo(x) => f(x.gc.get()),
                Valor::Tipo(x) => f(x.gc.get()),
                _ => {}
            }
        }
        match self {
            Vivo::Lista(l) => match l.itens.try_borrow() {
                // um 'para cada' ainda percorre estes itens: as referências deles também são do
                // laço, e não só da lista; fica vivo, como quando o conteúdo está emprestado
                Ok(itens) if itens.compartilhado() => false,
                Ok(itens) => {
                    // as listas compactas não guardam contêineres
                    if let crate::valores::Vetor::Valores(vs) = &**itens {
                        for v in vs.iter() {
                            valor(v, f);
                        }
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
                f(r.tipo.gc.get());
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
                    f(cel.gc.get());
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
                    if let crate::valores::Vetor::Valores(vs) = &mut **itens {
                        lixo.extend(std::mem::take(vs));
                    }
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
    if DESLIGADO.with(|d| d.get()) {
        return 0;
    }
    // 1. os objetos analisados: só os jovens, ou todos na coleta completa
    let base = VELHOS_NA_ULTIMA_COMPLETA.with(|b| b.get());
    let (completa, ini, vivos) = REGISTRO.with(|r| {
        // SAFETY: segurar só aumenta contagens (nada é liberado aqui)
        let r = unsafe { &*r.get() };
        let completa = r.velhos >= 2 * base + limiar_minimo();
        let ini = if completa { 0 } else { r.velhos };
        let vivos: Vec<Vivo> = r.e[ini..].iter().map(|&e| unsafe { segurar(e) }).collect();
        (completa, ini, vivos)
    });
    let n = vivos.len();
    // posição no registro (gc) -> índice em `vivos`: enquanto seguramos os objetos, ninguém entra
    // nem sai do registro
    let indice = |s: u32| -> Option<usize> {
        let j = (s as usize).wrapping_sub(1).wrapping_sub(ini);
        if s != 0 && j < n {
            Some(j)
        } else {
            None
        }
    };
    // 2. referências externas = total - (1 nossa) - internas
    let mut refs: Vec<isize> = vivos.iter().map(|v| v.fortes() as isize - 1).collect();
    let mut bloqueado = vec![false; n];
    for (i, v) in vivos.iter().enumerate() {
        let ok = v.filhos(&mut |s| {
            if let Some(j) = indice(s) {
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
        vivos[i].filhos(&mut |s| {
            if let Some(j) = indice(s) {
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
    // os sobreviventes viram velhos (o lixo sai do registro ao ser liberado, logo abaixo)
    REGISTRO.with(|r| {
        let r = unsafe { &mut *r.get() };
        r.velhos = r.e.len();
    });
    drop(vivos);
    drop(lixo);
    if completa {
        let velhos = REGISTRO.with(|r| unsafe { (*r.get()).velhos });
        VELHOS_NA_ULTIMA_COMPLETA.with(|b| b.set(velhos));
    }
    LIMIAR.with(|l| l.set(limiar_minimo()));
    desfeitos
}

#[allow(dead_code)]
pub fn desligar(sim: bool) {
    DESLIGADO.with(|d| d.set(sim));
}
