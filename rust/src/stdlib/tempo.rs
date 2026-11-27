//! Data, hora e tempo.

use super::*;
use chrono::{Datelike, Local, TimeZone, Timelike};

const DIAS: [&str; 7] = ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"];

pub fn registrar(r: &mut Registro) {
    r.f("agora", "", Some("mapa"), None, "Mapa com a data e a hora atuais: ano, mês, dia, hora, minuto, segundo e dia_da_semana.", agora);
    r.f("data_atual", "", Some("texto"), None, "Data de hoje no formato DD/MM/AAAA.", data_atual);
    r.f("hora_atual", "", Some("texto"), None, "Hora atual no formato HH:MM:SS.", hora_atual);
    r.f("tempo", "", Some("decimal"), None, "Segundos decorridos desde 01/01/1970 (útil para medir durações).", tempo);
    r.f("espere", "segundos", Some("nulo"), None, "Pausa o programa pela quantidade de segundos indicada.", espere);
    r.f("data_hora_iso", "[segundos]", Some("texto"), Some("data_hora_iso([segundos])"), "Data e hora no padrão ISO 8601 (2026-11-22T18:30:00), boa para guardar em bancos e APIs.\nSem argumento usa o momento atual; com `segundos` (como os de tempo()) converte aquele instante.", data_hora_iso);
}

fn agora(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    let d = Local::now();
    Ok(Valor::mapa_de(vec![
        ("ano", Valor::Int(d.year() as i64)),
        ("mês", Valor::Int(d.month() as i64)),
        ("dia", Valor::Int(d.day() as i64)),
        ("hora", Valor::Int(d.hour() as i64)),
        ("minuto", Valor::Int(d.minute() as i64)),
        ("segundo", Valor::Int(d.second() as i64)),
        ("dia_da_semana", Valor::texto(DIAS[d.weekday().num_days_from_monday() as usize])),
    ]))
}

fn data_atual(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(Local::now().format("%d/%m/%Y").to_string()))
}

fn hora_atual(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(Local::now().format("%H:%M:%S").to_string()))
}

pub fn agora_segundos() -> f64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    d.as_secs() as f64 + d.subsec_nanos() as f64 / 1e9
}

fn tempo(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Dec(agora_segundos()))
}

fn espere(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_numero("espere", 1, &a[0])?;
    let s = crate::ops::para_decimal(&a[0])?;
    if s < 0.0 {
        return Err(erro("G322", "A função espere() não aceita tempo negativo."));
    }
    vm.flush();
    if s.is_nan() {
        return Err(erro("G322", "A função espere() não aceita tempo negativo."));
    }
    let dur = std::time::Duration::try_from_secs_f64(s).map_err(|_| crate::erros::falha_estouro())?;
    // dorme em pedaços para responder ao Ctrl+C
    let fim = std::time::Instant::now() + dur;
    loop {
        let agora = std::time::Instant::now();
        if agora >= fim {
            break;
        }
        crate::interrupcao::verificar()?;
        std::thread::sleep((fim - agora).min(std::time::Duration::from_millis(100)));
    }
    Ok(Valor::Nulo)
}

/// `datetime.fromtimestamp(t)` do Python (microssegundos arredondados metade para o par).
fn de_segundos(t: f64) -> Option<chrono::DateTime<Local>> {
    if !t.is_finite() {
        return None;
    }
    let inteiro = t.trunc();
    let frac = t - inteiro;
    let mut us = (frac * 1e6).round_ties_even() as i64;
    let mut seg = inteiro as i64;
    if us >= 1_000_000 {
        seg += 1;
        us -= 1_000_000;
    } else if us < 0 {
        seg -= 1;
        us += 1_000_000;
    }
    Local.timestamp_opt(seg, (us * 1000) as u32).single()
}

fn data_hora_iso(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let d = match opt_nulo(a, 0) {
        None => Local::now(),
        Some(s) => {
            exige_numero("data_hora_iso", 1, s)?;
            let t = crate::ops::para_decimal(s)?;
            match de_segundos(t) {
                Some(d) => d,
                None => return Err(erro("G322", "O instante informado a data_hora_iso() está fora do intervalo de datas válido.")),
            }
        }
    };
    Ok(Valor::texto(d.format("%Y-%m-%dT%H:%M:%S").to_string()))
}
