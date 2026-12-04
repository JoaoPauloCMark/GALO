//! Ctrl+C: o sinal só marca um indicador; a máquina virtual o confere em pontos seguros
//! (laços e chamadas) e encerra a execução de forma organizada.

use crate::erros::{Falha, Res};
use std::sync::atomic::{AtomicBool, Ordering};

static INTERROMPIDO: AtomicBool = AtomicBool::new(false);
static INSTALADO: AtomicBool = AtomicBool::new(false);
/// "Há algo a conferir": Ctrl+C ou coleta de ciclos pendente. É o único indicador que a
/// máquina virtual lê nos laços e chamadas; o resto só é consultado quando ele está ligado.
static ATENCAO: AtomicBool = AtomicBool::new(false);

pub fn instalar() {
    if INSTALADO.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = ctrlc::set_handler(|| {
        INTERROMPIDO.store(true, Ordering::SeqCst);
        ATENCAO.store(true, Ordering::SeqCst);
    });
}

/// Endereço do indicador geral (o código compilado o lê nas voltas de laço).
pub fn endereco_atencao() -> *const u8 {
    ATENCAO.as_ptr() as *const u8
}

#[inline(always)]
pub fn atencao() -> bool {
    ATENCAO.load(Ordering::Relaxed)
}

/// Pede que a máquina virtual confira os indicadores no próximo ponto seguro.
pub fn chamar_atencao() {
    ATENCAO.store(true, Ordering::SeqCst);
}

/// Desliga o indicador geral (antes de conferir os indicadores específicos).
pub fn limpar_atencao() {
    ATENCAO.store(false, Ordering::SeqCst);
}

#[inline(always)]
pub fn interrompido() -> bool {
    INTERROMPIDO.load(Ordering::Relaxed)
}

pub fn limpar() {
    INTERROMPIDO.store(false, Ordering::SeqCst);
}

#[inline(always)]
pub fn verificar() -> Res<()> {
    if interrompido() {
        limpar();
        return Err(Falha::Interrupcao);
    }
    Ok(())
}
