//! Banco de dados SQL (SQLite), embutido e sem servidor.
//!
//!     defina banco como abrir_banco("dados.db")       # ou ":memória:"
//!     banco.executar("CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, nome TEXT)")
//!     defina id como banco.inserir("INSERT INTO t (nome) VALUES (?)", ["Ana"])
//!     defina linhas como banco.consultar("SELECT * FROM t WHERE nome = ?", ["Ana"])
//!
//! Valores sempre são passados como parâmetros (`?` ou `:nome`), nunca colados no texto do
//! SQL: isso impede ataques de injeção de SQL.

use super::*;
use rusqlite::types::{Value as SqlValor, ValueRef};
use rusqlite::Connection;
use rusqlite::fallible_iterator::FallibleIterator;
use std::cell::RefCell;

pub fn registrar(r: &mut Registro) {
    r.f("abrir_banco", "caminho", None, Some("abrir_banco(caminho)"), "Abre (ou cria) um banco de dados SQLite. Use \":memória:\" para um banco temporário.\nDevolve um BancoDeDados com os métodos executar, executar_script, inserir, consultar,\nconsultar_um, transação e fechar. Valores entram sempre como parâmetros (? ou :nome).", abrir_banco);
}

struct Banco {
    conn: Option<Connection>,
    em_transacao: bool,
}

const TRADUCOES: &[(&str, &str, Option<&str>)] = &[
    (r"no such table: (.+)", "a tabela '{0}' não existe", Some("Crie a tabela com CREATE TABLE antes de usá-la.")),
    (r"no such column: (.+)", "a coluna '{0}' não existe", Some("Confira o nome da coluna na definição da tabela.")),
    (r"table (.+) already exists", "a tabela '{0}' já existe", Some("Use CREATE TABLE IF NOT EXISTS.")),
    (r"UNIQUE constraint failed: (.+)", "já existe um registro com o mesmo valor em {0}", None),
    (r"NOT NULL constraint failed: (.+)", "o valor de {0} é obrigatório", None),
    (r"FOREIGN KEY constraint failed", "a referência aponta para um registro que não existe", None),
    (r#"near "(.+)": syntax error"#, "erro de sintaxe no SQL perto de '{0}'", None),
    (r"incomplete input", "o comando SQL está incompleto", None),
    (r"Incorrect number of bindings supplied. The current statement uses (\d+), and there are (\d+) supplied.", "o SQL usa {0} parâmetro(s), mas foram informados {1}", Some("Cada ? no SQL precisa de um valor na lista de parâmetros.")),
    (r"You did not supply a value for binding parameter :(\w+).", "faltou o valor do parâmetro :{0}", None),
];

fn erro_sql(msg: &str) -> Falha {
    for (padrao, traducao, sugestao) in TRADUCOES {
        let re = fancy_regex::Regex::new(padrao).unwrap();
        if let Ok(Some(c)) = re.captures(msg) {
            let mut t = traducao.to_string();
            for i in 1..c.len() {
                t = t.replace(&format!("{{{}}}", i - 1), c.get(i).map_or("", |m| m.as_str()));
            }
            let mut e = crate::erros::GaloErro::execucao("G324", format!("Erro no banco de dados: {}.", t));
            e.suggestion = sugestao.map(|s| s.to_string());
            return Falha::Erro(Box::new(e));
        }
    }
    erro("G324", format!("Erro no banco de dados: {}.", msg))
}

fn mensagem_rusqlite(e: &rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqliteFailure(f, Some(m)) => {
            let _ = f;
            m.clone()
        }
        rusqlite::Error::SqliteFailure(f, None) => f.to_string(),
        outro => outro.to_string(),
    }
}

fn para_sql(v: &Valor, posicao: &str) -> Res<SqlValor> {
    Ok(match v {
        Valor::Nulo => SqlValor::Null,
        Valor::Int(i) => SqlValor::Integer(*i),
        Valor::Grande(_) => return Err(erro_sql("Python int too large to convert to SQLite INTEGER")),
        Valor::Dec(x) => SqlValor::Real(*x),
        Valor::Texto(t) => SqlValor::Text(t.s.to_string()),
        Valor::Bool(b) => SqlValor::Integer(*b as i64),
        _ => {
            return Err(erro_s(
                "G324",
                format!("O parâmetro {} do SQL é {}, que não pode ser guardado diretamente.", posicao, artigo_de(v)),
                "Guarde listas e mapas como texto com para_json(valor) e leia de volta com de_json(texto).",
            ))
        }
    })
}

enum Params {
    Nenhum,
    Lista(Vec<SqlValor>),
    Nomes(Vec<(String, SqlValor)>),
}

/// str(k) do Python para chaves de mapa.
fn str_python(k: &Valor) -> Res<String> {
    Ok(match k {
        Valor::Bool(true) => "True".into(),
        Valor::Bool(false) => "False".into(),
        Valor::Nulo => "None".into(),
        Valor::Dec(x) => crate::num::repr_decimal(*x),
        _ => display(k)?,
    })
}

fn parametros(fname: &str, p: Option<&Valor>) -> Res<Params> {
    match p {
        None | Some(Valor::Nulo) => Ok(Params::Nenhum),
        Some(Valor::Lista(l)) => {
            let itens = l.itens.borrow().clone();
            let mut out = Vec::new();
            for (i, v) in itens.iter().enumerate() {
                out.push(para_sql(v, &(i + 1).to_string())?);
            }
            Ok(Params::Lista(out))
        }
        Some(Valor::Mapa(m)) => {
            let itens = m.m.borrow().itens();
            let mut out: Vec<(String, SqlValor)> = Vec::new();
            for (k, v) in itens {
                let nome = str_python(&k)?;
                let sv = para_sql(&v, &format!(":{}", display(&k)?))?;
                if let Some(e) = out.iter_mut().find(|(n, _)| *n == nome) {
                    e.1 = sv;
                } else {
                    out.push((nome, sv));
                }
            }
            Ok(Params::Nomes(out))
        }
        Some(_) => Err(erro("G322", format!("Os parâmetros de {} devem ser uma lista (para ?) ou um mapa (para :nome).", fname))),
    }
}

/// O comando começa com INSERT/UPDATE/DELETE/REPLACE (depois de espaços e comentários)?
fn eh_dml(sql: &str) -> bool {
    let mut s = sql;
    loop {
        s = s.trim_start();
        if let Some(r) = s.strip_prefix("--") {
            s = r.find('\n').map(|i| &r[i..]).unwrap_or("");
        } else if let Some(r) = s.strip_prefix("/*") {
            s = r.find("*/").map(|i| &r[i + 2..]).unwrap_or("");
        } else {
            break;
        }
    }
    let inicio: String = s.chars().take(7).collect::<String>().to_lowercase();
    ["insert", "update", "delete", "replace"].iter().any(|k| inicio.starts_with(k))
}

struct Resultado {
    colunas: Vec<String>,
    linhas: Vec<Vec<Valor>>,
    rowcount: i64,
    lastrowid: Option<i64>,
}

fn valor_de(v: ValueRef) -> Valor {
    match v {
        ValueRef::Null => Valor::Nulo,
        ValueRef::Integer(i) => Valor::Int(i),
        ValueRef::Real(x) => Valor::Dec(x),
        ValueRef::Text(t) => Valor::texto(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Valor::texto(String::from_utf8_lossy(b).into_owned()),
    }
}

fn executar_sql(banco: &mut Banco, fname: &str, sql: &Valor, p: Option<&Valor>, so_um: bool) -> Res<Resultado> {
    let sql = exige_texto(fname, 1, sql)?.s.to_string();
    let Some(conn) = banco.conn.as_ref() else {
        return Err(erro("G324", "O banco de dados já foi fechado."));
    };
    let params = parametros(fname, p)?;
    let mut lote = rusqlite::Batch::new(conn, &sql);
    let mut stmt = match lote.next() {
        Ok(Some(s)) => s,
        Ok(None) => return Ok(Resultado { colunas: Vec::new(), linhas: Vec::new(), rowcount: -1, lastrowid: None }),
        Err(e) => return Err(erro_sql(&mensagem_rusqlite(&e))),
    };
    let tem_mais = !matches!(lote.next(), Ok(None));
    if tem_mais {
        return Err(erro_sql("You can only execute one statement at a time."));
    }
    let n = stmt.parameter_count();
    match &params {
        Params::Nenhum | Params::Lista(_) => {
            let vals: &[SqlValor] = match &params {
                Params::Lista(v) => v,
                _ => &[],
            };
            if vals.len() != n {
                return Err(erro_sql(&format!(
                    "Incorrect number of bindings supplied. The current statement uses {}, and there are {} supplied.",
                    n,
                    vals.len()
                )));
            }
            for (i, v) in vals.iter().enumerate() {
                stmt.raw_bind_parameter(i + 1, v).map_err(|e| erro_sql(&mensagem_rusqlite(&e)))?;
            }
        }
        Params::Nomes(m) => {
            for i in 1..=n {
                let nome = stmt.parameter_name(i).map(|s| s.to_string());
                let Some(nome) = nome else {
                    return Err(erro_sql(&format!("Binding {} has no name, but you supplied a dictionary (which has only names).", i)));
                };
                let chave = &nome[1..];
                let Some((_, v)) = m.iter().find(|(k, _)| k == chave) else {
                    return Err(erro_sql(&format!("You did not supply a value for binding parameter {}.", nome)));
                };
                stmt.raw_bind_parameter(i, v).map_err(|e| erro_sql(&mensagem_rusqlite(&e)))?;
            }
        }
    }
    let colunas: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
    let ncol = colunas.len();
    let mut linhas = Vec::new();
    {
        let mut rows = stmt.raw_query();
        loop {
            match rows.next() {
                Ok(Some(row)) => {
                    if ncol > 0 && (!so_um || linhas.is_empty()) {
                        let mut l = Vec::with_capacity(ncol);
                        for i in 0..ncol {
                            l.push(valor_de(row.get_ref(i).map_err(|e| erro_sql(&mensagem_rusqlite(&e)))?));
                        }
                        linhas.push(l);
                    }
                    if so_um && ncol > 0 {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => return Err(erro_sql(&mensagem_rusqlite(&e))),
            }
        }
    }
    let rowcount = if eh_dml(&sql) { conn.changes() as i64 } else { -1 };
    Ok(Resultado { colunas, linhas, rowcount, lastrowid: Some(conn.last_insert_rowid()) })
}

fn linha_mapa(colunas: &[String], valores: Vec<Valor>) -> Valor {
    let mut m = MapaInterno::default();
    for (c, v) in colunas.iter().zip(valores) {
        let t = Texto::de(c);
        m.por_chave(Chave::Texto(t.clone()), Valor::Texto(t), v);
    }
    Valor::mapa(m)
}

fn com_banco<T>(o: &Rc<Objeto>, f: impl FnOnce(&mut Banco) -> Res<T>) -> Res<T> {
    let mut d = o.dados.borrow_mut();
    let b = d.downcast_mut::<RefCell<Banco>>().ok_or_else(|| Falha::Interna("banco inválido".into()))?;
    let mut b = b.borrow_mut();
    f(&mut b)
}

fn abrir_banco(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let caminho = exige_texto("abrir_banco", 1, &a[0])?.s.to_string();
    let real = if [":memória:", ":memoria:", ":memory:"].contains(&caminho.as_str()) {
        ":memory:".to_string()
    } else {
        _vm.resolve_path(&caminho)
    };
    let conn = match Connection::open(&real) {
        Ok(c) => c,
        Err(e) => return Err(erro("G324", format!("Não foi possível abrir o banco de dados \"{}\": {}.", caminho, mensagem_rusqlite(&e)))),
    };
    if let Err(e) = conn.execute_batch("PRAGMA foreign_keys = ON") {
        return Err(erro("G324", format!("Não foi possível abrir o banco de dados \"{}\": {}.", caminho, mensagem_rusqlite(&e))));
    }
    let obj = Objeto::novo("BancoDeDados", Box::new(RefCell::new(Banco { conn: Some(conn), em_transacao: false })));
    objeto_metodo(&obj, "executar", 1, Some(2), Some("inteiro"), "Executa um comando SQL; devolve quantas linhas foram afetadas.", |_vm, o, a| {
        let r = com_banco(o, |b| executar_sql(b, "executar", &a[0], a.get(1), false))?;
        Ok(Valor::Int(r.rowcount.max(0)))
    });
    objeto_metodo(&obj, "executar_script", 1, Some(1), Some("nulo"), "Executa vários comandos SQL separados por ';' (sem parâmetros).", |_vm, o, a| {
        let sql = exige_texto("executar_script", 1, &a[0])?.s.to_string();
        com_banco(o, |b| {
            let Some(conn) = b.conn.as_ref() else {
                return Err(erro("G324", "O banco de dados já foi fechado."));
            };
            conn.execute_batch(&sql).map_err(|e| erro_sql(&mensagem_rusqlite(&e)))?;
            Ok(Valor::Nulo)
        })
    });
    objeto_metodo(&obj, "inserir", 1, Some(2), Some("inteiro"), "Executa um INSERT e devolve o id da linha criada.", |_vm, o, a| {
        let r = com_banco(o, |b| executar_sql(b, "inserir", &a[0], a.get(1), false))?;
        Ok(r.lastrowid.map(Valor::Int).unwrap_or(Valor::Nulo))
    });
    objeto_metodo(&obj, "consultar", 1, Some(2), Some("lista"), "Executa um SELECT e devolve uma lista de mapas (coluna -> valor).", |_vm, o, a| {
        let r = com_banco(o, |b| executar_sql(b, "consultar", &a[0], a.get(1), false))?;
        if r.colunas.is_empty() {
            return Ok(Valor::lista(Vec::new()));
        }
        let cols = r.colunas;
        Ok(Valor::lista(r.linhas.into_iter().map(|l| linha_mapa(&cols, l)).collect()))
    });
    objeto_metodo(&obj, "consultar_um", 1, Some(2), None, "Executa um SELECT e devolve a primeira linha (mapa) ou nulo.", |_vm, o, a| {
        let r = com_banco(o, |b| executar_sql(b, "consultar_um", &a[0], a.get(1), true))?;
        let cols = r.colunas;
        Ok(match r.linhas.into_iter().next() {
            Some(l) if !cols.is_empty() => linha_mapa(&cols, l),
            _ => Valor::Nulo,
        })
    });
    objeto_metodo(&obj, "transação", 1, Some(1), None, "Executa a função dentro de uma transação: tudo ou nada.", |vm, o, a| {
        exige_funcao("transação", 1, &a[0])?;
        let ja = com_banco(o, |b| Ok(b.em_transacao))?;
        if ja {
            return vm.call_value(&a[0], Vec::new());
        }
        com_banco(o, |b| {
            let Some(conn) = b.conn.as_ref() else {
                return Err(erro("G324", "O banco de dados já foi fechado."));
            };
            conn.execute_batch("BEGIN").map_err(|e| erro_sql(&mensagem_rusqlite(&e)))?;
            b.em_transacao = true;
            Ok(())
        })?;
        let r = vm.call_value(&a[0], Vec::new());
        let fim = com_banco(o, |b| {
            b.em_transacao = false;
            if let Some(conn) = b.conn.as_ref() {
                let cmd = if r.is_ok() { "COMMIT" } else { "ROLLBACK" };
                conn.execute_batch(cmd).map_err(|e| erro_sql(&mensagem_rusqlite(&e)))?;
            }
            Ok(())
        });
        let v = r?;
        fim?;
        Ok(v)
    });
    objeto_metodo(&obj, "fechar", 0, Some(0), Some("nulo"), "Fecha o banco de dados.", |_vm, o, _a| {
        com_banco(o, |b| {
            if let Some(c) = b.conn.take() {
                let _ = c.close();
            }
            Ok(Valor::Nulo)
        })
    });
    Ok(Valor::Objeto(obj))
}
