//! Funções de apoio chamadas pelo código compilado: tudo o que não vale a pena gerar em linha
//! (contagem de referências, acesso a listas, mapas e campos, funções internas, erros).
//!
//! Convenções: valores chegam como o par (tipo, conteúdo) de um `Valor` e são só emprestados,
//! menos o que vem em `ctx.arg` (a função fica com ele, dê certo ou não). O resultado vai para
//! `ctx.tmp`. O retorno é 0 (certo) ou 1 (erro, guardado em `vm.jit_erro`). Funções que leem a
//! pilha da VM (`*_d0`) consomem os valores de lá. Um pânico vira erro interno: ele não pode
//! atravessar o código gerado.

use super::Ctx;
use crate::bytecode::{op, Codigo, Const};
use crate::erros::{falha, falha_s, Falha, Res};
use crate::ops::{self, Proximo};
use crate::valores::*;
use crate::vm::Vm;
use std::mem::ManuallyDrop;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

/// Visão emprestada de um par (não libera nada ao sair de escopo).
#[inline(always)]
unsafe fn ver(t: u64, p: u64) -> ManuallyDrop<Valor> {
    ManuallyDrop::new(std::mem::transmute::<[u64; 2], Valor>([t, p]))
}

#[inline(always)]
unsafe fn vm<'a>(ctx: *mut Ctx) -> &'a mut Vm {
    &mut *(*ctx).vm
}

#[inline(always)]
unsafe fn codigo<'a>(ctx: *mut Ctx) -> &'a Codigo {
    &*(*ctx).code
}

#[inline(always)]
unsafe fn resultado(ctx: *mut Ctx, i: usize, v: Valor) {
    ptr::write((*ctx).tmp.as_mut_ptr().add(2 * i) as *mut Valor, v);
}

#[inline(always)]
unsafe fn tomar_arg(ctx: *mut Ctx) -> Valor {
    ptr::read((*ctx).arg.as_ptr() as *const Valor)
}

/// Endereço da posição `d` da pilha de operandos do quadro.
#[inline(always)]
unsafe fn slot(ctx: *mut Ctx, d: usize) -> *mut Valor {
    (*ctx).quadro.add((*ctx).nlocais + d)
}

/// A pilha da VM pode ter mudado de lugar (código GALO chamado por uma função interna).
#[inline(always)]
unsafe fn atualizar(ctx: *mut Ctx) {
    let v = vm(ctx);
    (*ctx).quadro = v.pilha.as_mut_ptr().add((*ctx).base);
}

/// Durante as funções de apoio a pilha da VM vai só até as variáveis locais do quadro: o que o
/// código compilado tem na pilha está em registradores (ou já foi consumido).
#[inline(always)]
unsafe fn sincronizar(ctx: *mut Ctx) {
    let v = vm(ctx);
    let n = (*ctx).base + (*ctx).nlocais;
    if v.pilha.len() > n {
        v.pilha.set_len(n);
    }
}

unsafe fn concluir(ctx: *mut Ctx, r: Res<Valor>) -> u64 {
    match r {
        Ok(v) => {
            resultado(ctx, 0, v);
            0
        }
        Err(e) => falhou(ctx, e),
    }
}

unsafe fn falhou(ctx: *mut Ctx, e: Falha) -> u64 {
    vm(ctx).jit_erro = Some(e);
    1
}

macro_rules! protegido {
    ($ctx:expr, $corpo:expr) => {{
        let ctx = $ctx;
        match catch_unwind(AssertUnwindSafe(|| $corpo)) {
            Ok(r) => r,
            Err(p) => {
                let msg = if let Some(s) = p.downcast_ref::<&str>() {
                    s.to_string()
                } else if let Some(s) = p.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "pânico".into()
                };
                falhou(ctx, Falha::Interna(format!("falha interna da máquina virtual: {}", msg)))
            }
        }
    }};
}

// ---------------------------------------------------------------- contagem de referências

pub unsafe extern "C" fn galo_jit_soltar(t: u64, p: u64) -> u64 {
    let _ = catch_unwind(|| drop(std::mem::transmute::<[u64; 2], Valor>([t, p])));
    0
}

/// Cópia com dono (conta mais uma referência; um iterador é copiado). Devolve o novo conteúdo.
pub unsafe extern "C" fn galo_jit_copiar(t: u64, p: u64) -> u64 {
    let v = ver(t, p);
    let c = (*v).clone();
    let w: [u64; 2] = std::mem::transmute(c);
    w[1]
}

// ---------------------------------------------------------------- operações

pub unsafe extern "C" fn galo_jit_binario(ctx: *mut Ctx, o: u64, at: u64, ap: u64, bt: u64, bp: u64) -> u64 {
    protegido!(ctx, {
        let a = ver(at, ap);
        let b = ver(bt, bp);
        let (a, b): (&Valor, &Valor) = (&a, &b);
        let r = match o as u32 {
            op::ADD => ops::op_add(a, b),
            op::SUB => ops::op_sub(a, b),
            op::MUL => ops::op_mul(a, b),
            op::DIV => ops::op_div(a, b),
            op::IDIV => ops::op_idiv(a, b),
            op::MOD => ops::op_mod(a, b),
            op::POW => ops::op_pow(a, b),
            op::EQ => equals(a, b).map(Valor::Bool),
            op::NE => equals(a, b).map(|x| Valor::Bool(!x)),
            op::LT => ops::op_lt(a, b).map(Valor::Bool),
            op::LE => ops::op_le(a, b).map(Valor::Bool),
            op::GT => ops::op_gt(a, b).map(Valor::Bool),
            op::GE => ops::op_ge(a, b).map(Valor::Bool),
            op::IN => ops::op_in(a, b).map(Valor::Bool),
            _ => Err(Falha::Interna("operação desconhecida no código compilado".into())),
        };
        concluir(ctx, r)
    })
}

pub unsafe extern "C" fn galo_jit_unario(ctx: *mut Ctx, o: u64, t: u64, p: u64) -> u64 {
    protegido!(ctx, {
        let a = ver(t, p);
        let r = match o as u32 {
            op::NEG => ops::op_neg(&a),
            op::POS => ops::op_pos(&a),
            _ => ops::op_not(&a),
        };
        concluir(ctx, r)
    })
}

/// Condição que não é booleana: sempre erro (G310).
pub unsafe extern "C" fn galo_jit_erro_booleano(ctx: *mut Ctx, contexto: u64, t: u64, p: u64) -> u64 {
    protegido!(ctx, {
        let v = ver(t, p);
        let r = match contexto {
            0 => ops::require_bool(&v, "A condição").map(|_| ()),
            1 => ops::require_bool(&v, "Cada lado do operador 'e'").map(|_| ()),
            2 => ops::require_bool(&v, "Cada lado do operador 'ou'").map(|_| ()),
            _ => ops::op_not(&v).map(|_| ()),
        };
        match r {
            Ok(()) => falhou(ctx, Falha::Interna("condição booleana tratada como erro".into())),
            Err(e) => falhou(ctx, e),
        }
    })
}

pub unsafe extern "C" fn galo_jit_indice(ctx: *mut Ctx, ot: u64, op_: u64, it: u64, ip: u64) -> u64 {
    protegido!(ctx, {
        let o = ver(ot, op_);
        let i = ver(it, ip);
        concluir(ctx, ops::index_get(&o, &i))
    })
}

pub unsafe extern "C" fn galo_jit_por_indice(ctx: *mut Ctx, ot: u64, op_: u64, it: u64, ip: u64) -> u64 {
    let v = tomar_arg(ctx);
    protegido!(ctx, {
        let o = ver(ot, op_);
        let i = ver(it, ip);
        // o mesmo caminho do interpretador (STORE_INDEX)
        if let (Valor::Lista(l), Valor::Int(k)) = (&*o, &*i) {
            let k = *k;
            l.recebe(&v);
            let mut itens = l.itens.borrow_mut();
            if k > 0 && (k as usize) <= itens.len() {
                let antigo = itens.trocar(k as usize - 1, v);
                drop(itens);
                descartar(antigo);
                return 0;
            }
            drop(itens);
            return match ops::index_set(&o, &i, v) {
                Ok(()) => 0,
                Err(e) => falhou(ctx, e),
            };
        }
        if let Valor::Mapa(m) = &*o {
            let r = m.por((*i).clone(), v);
            return match r {
                Ok(()) => 0,
                Err(e) => falhou(ctx, e),
            };
        }
        match ops::index_set(&o, &i, v) {
            Ok(()) => 0,
            Err(e) => falhou(ctx, e),
        }
    })
}

/// `obj.campo` (GET_FIELD da instrução `k`), com o cache de campos da instrução.
pub unsafe extern "C" fn galo_jit_campo(ctx: *mut Ctx, k: u64, ot: u64, op_: u64) -> u64 {
    protegido!(ctx, {
        let co = codigo(ctx);
        let k = k as usize;
        let arg = co.code[2 * k + 1] as usize;
        let obj = ver(ot, op_);
        let cel = co.cache_campo(k);
        let (id, i) = cel.get();
        if let Valor::Registro(r) = &*obj {
            if id == r.tipo.id && i & crate::vm::CACHE_METODO == 0 {
                if let Some(v) = r.valores.borrow().get(i as usize) {
                    let v = v.copia();
                    resultado(ctx, 0, v);
                    return 0;
                }
            }
            let chave = co.keys()[arg].as_str();
            if let Some(&i) = r.tipo.index.get(chave) {
                cel.set((r.tipo.id, i as u32));
                let v = r.valores.borrow()[i].clone();
                resultado(ctx, 0, v);
                return 0;
            }
        }
        sincronizar(ctx);
        let r = vm(ctx).field_get_k(&obj, &co.names[arg], co.keys()[arg].as_str());
        atualizar(ctx);
        concluir(ctx, r)
    })
}

/// `obj.campo = valor` (SET_FIELD da instrução `k`); o valor vem em `ctx.arg`.
pub unsafe extern "C" fn galo_jit_por_campo(ctx: *mut Ctx, k: u64, ot: u64, op_: u64) -> u64 {
    let v = tomar_arg(ctx);
    protegido!(ctx, {
        let co = codigo(ctx);
        let k = k as usize;
        let arg = co.code[2 * k + 1] as usize;
        let obj = ver(ot, op_);
        if let Valor::Registro(r) = &*obj {
            let cel = co.cache_campo(k);
            let (id, i) = cel.get();
            let i = if id == r.tipo.id {
                Some(i as usize)
            } else {
                let i = r.tipo.index.get(co.keys()[arg].as_str()).copied();
                if let Some(i) = i {
                    cel.set((r.tipo.id, i as u32));
                }
                i
            };
            if let Some(i) = i {
                let ok = match r.tipo.specs.get(i) {
                    Some(None) => true,
                    Some(Some(spec)) => {
                        let b = bit_de(&v);
                        b != 0 && spec.mascara & b != 0
                    }
                    None => false,
                };
                if ok {
                    let mut valores = r.valores.borrow_mut();
                    if let Some(campo) = valores.get_mut(i) {
                        let antigo = std::mem::replace(campo, v);
                        drop(valores);
                        descartar(antigo);
                        return 0;
                    }
                }
            }
        }
        sincronizar(ctx);
        let r = vm(ctx).field_set_k(&obj, &co.names[arg], co.keys()[arg].as_str(), v);
        atualizar(ctx);
        match r {
            Ok(()) => 0,
            Err(e) => falhou(ctx, e),
        }
    })
}

pub unsafe extern "C" fn galo_jit_global(ctx: *mut Ctx, arg: u64) -> u64 {
    protegido!(ctx, {
        let v = vm(ctx);
        let lig = &v.frames[(*ctx).fi].func.lig;
        let arg = arg as usize;
        let x = lig.globais.ler(lig.slots[arg]);
        if let Valor::SemValor = x {
            match &lig.internas[arg] {
                Some(b) => {
                    let b = b.clone();
                    resultado(ctx, 0, b);
                    0
                }
                None => {
                    let nome = codigo(ctx).names[arg].clone();
                    falhou(
                        ctx,
                        falha_s(
                            "G301",
                            format!("A variável \"{}\" ainda não tem valor neste ponto da execução.", nome),
                            "Ela é definida mais adiante no programa. Defina-a antes de executar o código que a utiliza.",
                        ),
                    )
                }
            }
        } else {
            resultado(ctx, 0, x);
            0
        }
    })
}

pub unsafe extern "C" fn galo_jit_por_global(ctx: *mut Ctx, arg: u64) -> u64 {
    let x = tomar_arg(ctx);
    protegido!(ctx, {
        let v = vm(ctx);
        let lig = v.frames[(*ctx).fi].func.lig.clone();
        let arg = arg as usize;
        let slot = lig.slots[arg];
        if !lig.globais.eh_definida(slot) {
            drop(x);
            let nome = codigo(ctx).names[arg].clone();
            return falhou(
                ctx,
                falha_s(
                    "G301",
                    format!("A variável \"{}\" ainda não tem valor neste ponto da execução.", nome),
                    "Ela é definida mais adiante no programa. Defina-a antes de executar o código que a utiliza.",
                ),
            );
        }
        lig.globais.gravar(slot, x);
        0
    })
}

/// Chama a função interna que está na posição `fd` da pilha (no quadro), com os `n` argumentos
/// logo acima. Consome a função e os argumentos; o resultado vai para `ctx.tmp`.
pub unsafe extern "C" fn galo_jit_nativa(ctx: *mut Ctx, fd: u64, n: u64, k: u64) -> u64 {
    protegido!(ctx, {
        let v = vm(ctx);
        let fnpos = (*ctx).base + (*ctx).nlocais + fd as usize;
        let n = n as usize;
        v.frames[(*ctx).fi].pc = 2 * k as usize + 2;
        v.pilha.set_len(fnpos + 1 + n);
        let nat = match &v.pilha[fnpos] {
            Valor::Nativa(x) => x.clone(),
            _ => {
                v.pilha.truncate((*ctx).base + (*ctx).nlocais);
                return falhou(ctx, Falha::Interna("chamada compilada sem função interna".into()));
            }
        };
        let aridade_ok = n >= nat.min_args && nat.max_args.map_or(true, |m| n <= m);
        let r = if let (Some(f), true) = (nat.pura, aridade_ok) {
            let args = std::slice::from_raw_parts(v.pilha.as_ptr().add(fnpos + 1), n);
            let r = f(v, args);
            v.pilha.truncate(fnpos);
            r
        } else {
            let args: Vec<Valor> = v.pilha.drain(fnpos + 1..).collect();
            v.pilha.truncate(fnpos);
            if !aridade_ok {
                crate::vm::check_native_arity(&nat, n).map(|()| Valor::Nulo)
            } else {
                (nat.fun)(v, &args)
            }
        };
        sincronizar(ctx);
        atualizar(ctx);
        concluir(ctx, r)
    })
}

/// Máximo de chamadas compiladas aninhadas na pilha do Rust; além disso, o interpretador faz a
/// chamada (sem usar a pilha do Rust).
pub const MAX_ANINHAMENTO: usize = 10_000;

/// Chama a função GALO que está na posição `fd` da pilha (com os `n` argumentos logo acima):
/// empilha o quadro e executa até ele retornar (o código compilado dela, se houver). Consome a
/// função e os argumentos; o resultado vai para `ctx.tmp`. Devolve 3, sem mexer em nada, quando
/// o interpretador deve fazer a chamada.
pub unsafe extern "C" fn galo_jit_chamar(ctx: *mut Ctx, fd: u64, n: u64, k: u64) -> u64 {
    let v = vm(ctx);
    if v.jit_aninhamento >= MAX_ANINHAMENTO {
        return 3;
    }
    let fnpos = (*ctx).base + (*ctx).nlocais + fd as usize;
    let n = n as usize;
    let topo = fnpos + 1 + n;
    let p = v.pilha.as_mut_ptr();
    // a função passa da pilha para o quadro; o lugar dela recebe o resultado
    let c: std::rc::Rc<Closure> = match ptr::read(p.add(fnpos)) {
        Valor::Funcao(c) => c,
        outro => {
            ptr::write(p.add(fnpos), outro);
            return 3;
        }
    };
    ptr::write(p.add(fnpos), Valor::Nulo);
    v.frames.get_unchecked_mut((*ctx).fi).pc = 2 * k as usize + 2;
    let co: &Codigo = &*(&*c.code as *const Codigo);
    let e = co.entrada();
    // caminho curto: função compilada, número certo de argumentos, sem tipos a conferir
    if n == e.nparams && !e.typed && v.frames.len() < v.max_frames {
        if let (Some(espaco), Some((comp, ent))) = (e.espaco, super::entrada_inicial(co)) {
            if v.pilha.capacity() < topo + espaco + 2 {
                v.pilha.set_len(topo);
                v.pilha.reserve(espaco + 64);
            }
            let p = v.pilha.as_mut_ptr();
            for i in 0..e.extras {
                ptr::write(p.add(topo + i), Valor::Nulo);
            }
            v.pilha.set_len(topo + e.extras);
            v.frames.push(crate::vm::Quadro { func: c, pc: 0, base: fnpos + 1, inicio: fnpos });
            let fi2 = v.frames.len() - 1;
            v.jit_aninhamento += 1;
            let st = super::executar_em(v, comp, co, fi2, fnpos + 1, ent);
            let r = match st {
                super::Resultado::Retornou(x) => {
                    // desempilha o quadro: variáveis da função chamada (as triviais não precisam
                    // ser liberadas); a pilha volta às variáveis deste quadro
                    let q = v.frames.pop();
                    if v.tratadores.last().map_or(false, |t| t.quadro >= fi2) {
                        v.cortar_quadros(fi2);
                    }
                    let len = v.pilha.len();
                    v.pilha.set_len((*ctx).base + (*ctx).nlocais);
                    let p = v.pilha.as_mut_ptr();
                    for i in fnpos + 1..len {
                        let s = &mut *p.add(i);
                        if !s.trivial() {
                            ptr::drop_in_place(s);
                        }
                    }
                    drop(q);
                    v.jit_aninhamento -= 1;
                    resultado(ctx, 0, x);
                    atualizar(ctx);
                    return 0;
                }
                outro => protegido!(ctx, {
                    let r = match outro {
                        super::Resultado::Erro(f) => v.continuar_com_erro(f, fi2),
                        _ => v.executar(fi2),
                    };
                    terminar_chamada(ctx, r, fi2, fnpos)
                }),
            };
            v.jit_aninhamento -= 1;
            return r;
        }
    }
    protegido!(ctx, {
        if v.pilha.capacity() < topo + 64 {
            v.pilha.set_len(topo);
            v.pilha.reserve(256);
        }
        v.pilha.set_len(topo);
        match v.new_frame(c, fnpos, n) {
            Err(e) => {
                v.pilha.truncate(fnpos);
                sincronizar(ctx);
                atualizar(ctx);
                falhou(ctx, e)
            }
            Ok(()) => {
                let stop = v.frames.len() - 1;
                v.jit_aninhamento += 1;
                let r = v.executar(stop);
                v.jit_aninhamento -= 1;
                terminar_chamada(ctx, r, stop, fnpos)
            }
        }
    })
}

/// Termina uma chamada direta (código compilado chamando código compilado) que não acabou num
/// `retorne`: a função chamada saiu para o interpretador (`st` = SAIU), deu erro (ERRO) ou recusou
/// a entrada (NAO_ENTROU). `c2` é o contexto dela; o quadro dela é o `fi2`.
pub unsafe extern "C" fn galo_jit_terminar(ctx: *mut Ctx, c2: *mut Ctx, st: u64, fi2: u64) -> u64 {
    let fi2 = fi2 as usize;
    let c2 = &mut *c2;
    let fnpos = c2.base - 1;
    protegido!(ctx, {
        let v = vm(ctx);
        let st = st as u32;
        if st == super::SAIU || st == super::ERRO {
            super::aplicar_ajustes(c2);
            v.frames[fi2].pc = c2.pc as usize;
            v.pilha.set_len(c2.base + c2.nlocais + c2.altura as usize);
        } else {
            let co: &Codigo = &*c2.code;
            let comp = co.jit.compilado.get();
            if !comp.is_null() {
                super::registrar_recusa(co, &*comp);
            }
        }
        let r = if st == super::ERRO {
            let f = v.jit_erro.take().unwrap_or_else(|| Falha::Interna("erro sem descrição no código compilado".into()));
            v.continuar_com_erro(f, fi2)
        } else {
            v.executar(fi2)
        };
        terminar_chamada(ctx, r, fi2, fnpos)
    })
}

/// `retorne` numa função chamada direto, com algum `tente` ativo: os blocos dela deixam de valer.
pub unsafe extern "C" fn galo_jit_cortar_tratadores(ctx: *mut Ctx, fi2: u64) -> u64 {
    vm(ctx).cortar_quadros(fi2 as usize);
    0
}

/// Fim de uma chamada feita pelo interpretador (o quadro `stop` já retornou, ou deu erro).
unsafe fn terminar_chamada(ctx: *mut Ctx, r: Res<Valor>, stop: usize, fnpos: usize) -> u64 {
    let v = vm(ctx);
    if r.is_err() {
        v.cortar_quadros(stop);
        v.pilha.truncate(fnpos);
    }
    sincronizar(ctx);
    atualizar(ctx);
    concluir(ctx, r)
}

// ---------------------------------------------------------------- iteração

pub unsafe extern "C" fn galo_jit_nova_faixa(atual: i64, fim: i64, passo: i64, acabou: u64) -> u64 {
    Box::into_raw(Box::new(Iterador::Faixa { atual, fim, passo, acabou: acabou != 0 })) as u64
}

pub unsafe extern "C" fn galo_jit_iterador(ctx: *mut Ctx, dois: u64, t: u64, p: u64) -> u64 {
    protegido!(ctx, {
        let x = ver(t, p);
        concluir(ctx, ops::make_iter(&x, dois == 1))
    })
}

/// `para i de a até b [passo p]` com valores que não são todos inteiros (na pilha, em `d0`).
pub unsafe extern "C" fn galo_jit_faixa_geral(ctx: *mut Ctx, d0: u64, tem_passo: u64) -> u64 {
    let d0 = d0 as usize;
    let ini = ptr::read(slot(ctx, d0));
    let fim = ptr::read(slot(ctx, d0 + 1));
    let passo = if tem_passo != 0 { Some(ptr::read(slot(ctx, d0 + 2))) } else { None };
    protegido!(ctx, concluir(ctx, ops::make_range(&ini, &fim, passo.as_ref())))
}

pub unsafe extern "C" fn galo_jit_repita(ctx: *mut Ctx, t: u64, p: u64) -> u64 {
    protegido!(ctx, {
        let x = ver(t, p);
        concluir(ctx, ops::make_repeat(&x))
    })
}

/// Próximo item de um iterador: 0 = item(s) em `ctx.tmp`, 1 = acabou, 2 = erro.
pub unsafe extern "C" fn galo_jit_proximo(ctx: *mut Ctx, t: u64, p: u64, dois: u64) -> u64 {
    if t as i64 != super::etiqueta::ITER {
        vm(ctx).jit_erro = Some(Falha::Interna("FOR_ITER sem iterador".into()));
        return 2;
    }
    let r = catch_unwind(AssertUnwindSafe(|| {
        let it = &mut *(p as *mut Iterador);
        ops::proximo(it)
    }));
    match r {
        Ok(Ok(Proximo::Um(v))) if dois == 0 => {
            resultado(ctx, 0, v);
            0
        }
        Ok(Ok(Proximo::Dois(a, b))) if dois == 1 => {
            resultado(ctx, 0, a);
            resultado(ctx, 1, b);
            0
        }
        Ok(Ok(Proximo::Fim)) => 1,
        Ok(Ok(_)) => {
            vm(ctx).jit_erro = Some(Falha::Interna("iterador com itens do tamanho errado".into()));
            2
        }
        Ok(Err(e)) => {
            vm(ctx).jit_erro = Some(e);
            2
        }
        Err(_) => {
            vm(ctx).jit_erro = Some(Falha::Interna("falha interna da máquina virtual: pânico".into()));
            2
        }
    }
}

// ---------------------------------------------------------------- construções (da pilha)

pub unsafe extern "C" fn galo_jit_lista(ctx: *mut Ctx, d0: u64, n: u64) -> u64 {
    let n = n as usize;
    let p = slot(ctx, d0 as usize);
    let lista = if n > 0 && matches!(&*p, Valor::Int(_) | Valor::Dec(_) | Valor::Bool(_)) {
        // talvez compacta (todos do mesmo tipo simples)
        Valor::lista_de(crate::valores::Vetor::da_memoria(p, n))
    } else {
        let mut itens: Vec<Valor> = Vec::with_capacity(n);
        ptr::copy_nonoverlapping(p, itens.as_mut_ptr(), n);
        itens.set_len(n);
        Valor::lista(itens)
    };
    resultado(ctx, 0, lista);
    0
}

/// BUILD_MAP: `n` pares (chave, valor) na pilha, a partir de `d0` (consumidos).
pub unsafe extern "C" fn galo_jit_mapa(ctx: *mut Ctx, d0: u64, n: u64) -> u64 {
    let vals = tirar(ctx, d0 as usize, 2 * n as usize);
    protegido!(ctx, {
        let mut m = MapaInterno::default();
        let mut it = vals.into_iter();
        while let (Some(k), Some(v)) = (it.next(), it.next()) {
            if let Err(e) = validar_chave(&k) {
                return falhou(ctx, e);
            }
            m.por_valida(k, v);
        }
        resultado(ctx, 0, Valor::mapa(m));
        0
    })
}

unsafe fn tirar(ctx: *mut Ctx, d0: usize, n: usize) -> Vec<Valor> {
    let mut v: Vec<Valor> = Vec::with_capacity(n);
    ptr::copy_nonoverlapping(slot(ctx, d0), v.as_mut_ptr(), n);
    v.set_len(n);
    v
}

pub unsafe extern "C" fn galo_jit_texto(ctx: *mut Ctx, d0: u64, n: u64) -> u64 {
    let vals = tirar(ctx, d0 as usize, n as usize);
    protegido!(ctx, {
        let mut s = String::new();
        for v in &vals {
            match v {
                Valor::Texto(tx) => s.push_str(&tx.s),
                Valor::Int(n) => crate::vm::escrever_inteiro(&mut s, *n),
                v => match display(v) {
                    Ok(d) => s.push_str(&d),
                    Err(e) => return falhou(ctx, e),
                },
            }
        }
        resultado(ctx, 0, Valor::texto(s));
        0
    })
}

pub unsafe extern "C" fn galo_jit_mostrar(ctx: *mut Ctx, d0: u64, n: u64) -> u64 {
    let vals = tirar(ctx, d0 as usize, n as usize);
    protegido!(ctx, {
        let mut s = String::new();
        for (i, v) in vals.iter().enumerate() {
            if i > 0 {
                s.push(' ');
            }
            match v {
                Valor::Texto(tx) => s.push_str(&tx.s),
                v => match display(v) {
                    Ok(d) => s.push_str(&d),
                    Err(e) => return falhou(ctx, e),
                },
            }
        }
        s.push('\n');
        vm(ctx).write(&s);
        0
    })
}

pub unsafe extern "C" fn galo_jit_registro(ctx: *mut Ctx, d0: u64, n: u64) -> u64 {
    let mut vals = tirar(ctx, d0 as usize, n as usize + 1);
    let tipo = vals.remove(0);
    protegido!(ctx, {
        let tipo = match tipo {
            Valor::Tipo(t) => t,
            _ => return falhou(ctx, Falha::Interna("NEW_RECORD sem tipo".into())),
        };
        let r = std::rc::Rc::new(Registro { tipo, valores: std::cell::RefCell::new(vals), gc: Rastro::novo() });
        crate::coletor::rastrear_registro(&r);
        resultado(ctx, 0, Valor::Registro(r));
        0
    })
}

// ---------------------------------------------------------------- variáveis capturadas

/// LOAD_CELL (tipo 0: variável local `i` do quadro, que guarda a célula) ou LOAD_FREE (tipo 1).
pub unsafe extern "C" fn galo_jit_celula(ctx: *mut Ctx, tipo: u64, i: u64) -> u64 {
    protegido!(ctx, {
        let i = i as usize;
        let co = codigo(ctx);
        let v = if tipo == 0 {
            match &*(*ctx).quadro.add(i) {
                Valor::Celula(c) => c.valor.borrow().clone(),
                _ => return falhou(ctx, Falha::Interna("LOAD_CELL sem célula".into())),
            }
        } else {
            let f = &vm(ctx).frames[(*ctx).fi].func;
            f.cells[i].valor.borrow().clone()
        };
        if let Valor::SemValor = v {
            let e = if tipo == 0 {
                falha("G318", format!("'{}' foi usada antes de receber um valor.", co.local_names[i]))
            } else {
                falha_s(
                    "G318",
                    format!("'{}' foi usada antes de receber um valor.", co.free_names[i]),
                    "A função foi chamada antes de a variável ser definida.",
                )
            };
            return falhou(ctx, e);
        }
        resultado(ctx, 0, v);
        0
    })
}

pub unsafe extern "C" fn galo_jit_por_celula(ctx: *mut Ctx, tipo: u64, i: u64) -> u64 {
    let v = tomar_arg(ctx);
    protegido!(ctx, {
        let i = i as usize;
        let cel = if tipo == 0 {
            match &*(*ctx).quadro.add(i) {
                Valor::Celula(c) => c.clone(),
                _ => return falhou(ctx, Falha::Interna("STORE_CELL sem célula".into())),
            }
        } else {
            vm(ctx).frames[(*ctx).fi].func.cells[i].clone()
        };
        let antigo = std::mem::replace(&mut *cel.valor.borrow_mut(), v);
        drop(antigo);
        0
    })
}

pub unsafe extern "C" fn galo_jit_arg_falta(ctx: *mut Ctx, i: u64) -> u64 {
    match &*(*ctx).quadro.add(i as usize) {
        Valor::SemValor => 1,
        Valor::Celula(c) => matches!(*c.valor.borrow(), Valor::SemValor) as u64,
        _ => 0,
    }
}

/// CHECK_TYPE com a constante `k`: o valor (convertido, se for o caso) vai para `ctx.tmp`.
pub unsafe extern "C" fn galo_jit_tipo(ctx: *mut Ctx, k: u64, t: u64, p: u64) -> u64 {
    protegido!(ctx, {
        let co = codigo(ctx);
        let tc = match &co.consts[k as usize] {
            Const::Tipo(tc) => tc.clone(),
            _ => return falhou(ctx, Falha::Interna("CHECK_TYPE inválido".into())),
        };
        let v = ver(t, p);
        match coerce((*v).clone(), &tc.spec) {
            Some(c) => {
                resultado(ctx, 0, c);
                0
            }
            None => {
                let label = crate::nomes::primeira_maiuscula(&tc.label);
                falhou(
                    ctx,
                    falha(
                        "G315",
                        format!("{} é do tipo {}, mas recebeu {}.", label, describe_spec(&tc.spec.nomes), artigo_de(&v)),
                    ),
                )
            }
        }
    })
}
