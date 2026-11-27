//! Instala a extensão da GALO nos editores de código desta máquina (comando `galo extensao`).
//!
//! A extensão (galo.vsix) traz realce de sintaxe, autocompletar, erros enquanto se digita e
//! comandos para executar programas. Os instaladores a colocam ao lado do executável `galo`;
//! numa cópia do código-fonte, ela fica em vscode-extension/.

use std::path::{Path, PathBuf};
use std::process::Command;

const EDITORES: &[(&str, &str)] = &[
    ("VS Code", "code"),
    ("VS Code Insiders", "code-insiders"),
    ("Cursor", "cursor"),
    ("VSCodium", "codium"),
    ("Windsurf", "windsurf"),
];

fn aplicativo_mac(comando: &str) -> &'static str {
    match comando {
        "code" => "Visual Studio Code.app/Contents/Resources/app/bin/code",
        "code-insiders" => "Visual Studio Code - Insiders.app/Contents/Resources/app/bin/code",
        "cursor" => "Cursor.app/Contents/Resources/app/bin/cursor",
        "codium" => "VSCodium.app/Contents/Resources/app/bin/codium",
        _ => "Windsurf.app/Contents/Resources/app/bin/windsurf",
    }
}

const PAGINA_DE_DOWNLOAD: &str = "https://github.com/JoaoPauloCMark/GALO/releases/latest";

/// Procura um comando no PATH (como shutil.which).
pub fn which(comando: &str) -> Option<PathBuf> {
    let caminho = std::env::var_os("PATH")?;
    let extensoes: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into()).split(';').map(|s| s.to_lowercase()).collect()
    } else {
        vec![String::new()]
    };
    for pasta in std::env::split_paths(&caminho) {
        for ext in &extensoes {
            let p = pasta.join(format!("{}{}", comando, ext));
            if p.is_file() && executavel(&p) {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(unix)]
fn executavel(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
fn executavel(_p: &Path) -> bool {
    true
}

/// Caminho do galo.vsix: ao lado do executável (instaladores) ou no código-fonte.
pub fn encontrar_vsix() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let pasta = exe.parent()?.to_path_buf();
    let mut candidatos = vec![pasta.join("galo.vsix")];
    if let Some(p) = pasta.parent() {
        candidatos.push(p.join("galo.vsix"));
        candidatos.push(p.join("share").join("galo").join("galo.vsix"));
    }
    for c in candidatos {
        if c.is_file() {
            return Some(c);
        }
    }
    // cópia do código-fonte: rust/target/<perfil>/galo -> vscode-extension/*.vsix
    let mut dir = Some(pasta.as_path());
    while let Some(d) = dir {
        let ext = d.join("vscode-extension");
        if ext.is_dir() {
            let mut vsix: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&ext)
                .ok()?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().map_or(false, |x| x == "vsix"))
                .filter_map(|p| std::fs::metadata(&p).and_then(|m| m.modified()).ok().map(|t| (t, p)))
                .collect();
            vsix.sort();
            return vsix.pop().map(|(_, p)| p);
        }
        dir = d.parent();
    }
    None
}

pub fn encontrar_editores() -> Vec<(String, PathBuf)> {
    let mut achados = Vec::new();
    let pastas_mac: Vec<PathBuf> = if cfg!(target_os = "macos") {
        let mut v = vec![PathBuf::from("/Applications")];
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join("Applications"));
        }
        v
    } else {
        Vec::new()
    };
    for (nome, comando) in EDITORES {
        let mut caminho = which(comando);
        if caminho.is_none() {
            for pasta in &pastas_mac {
                let dentro = pasta.join(aplicativo_mac(comando));
                if dentro.is_file() && executavel(&dentro) {
                    caminho = Some(dentro);
                    break;
                }
            }
        }
        if let Some(c) = caminho {
            achados.push((nome.to_string(), c));
        }
    }
    achados
}

pub fn instalar_extensao(args: &[String]) -> i32 {
    let mut editores: Option<Vec<(String, PathBuf)>> = None;
    if !args.is_empty() {
        if args.len() == 2 && args[0] == "--editor" {
            let nome = Path::new(&args[1]).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            editores = Some(vec![(nome, PathBuf::from(&args[1]))]);
        } else {
            eprint!("Uso: galo extensao [--editor caminho/do/comando/do/editor]\n");
            return 64;
        }
    }
    let Some(vsix) = encontrar_vsix() else {
        crate::cli::out(&format!(
            "Não encontrei a extensão da GALO (galo.vsix) nesta instalação.\nEla vem junto com os instaladores: {}\n",
            PAGINA_DE_DOWNLOAD
        ));
        return 3;
    };
    let editores = editores.unwrap_or_else(encontrar_editores);
    if editores.is_empty() {
        crate::cli::out("Nenhum editor compatível encontrado (VS Code, Cursor, VSCodium, Windsurf).\nDepois de instalar um deles, rode de novo:  galo extensao\n");
        return 0;
    }
    let mut falhas = 0;
    for (nome, comando) in &editores {
        let mut c = Command::new(comando);
        c.arg("--install-extension").arg(&vsix).arg("--force");
        c.env_remove("ELECTRON_RUN_AS_NODE");
        let r = c.output();
        let (ok, detalhe) = match r {
            Ok(o) => {
                let ok = o.status.success();
                let texto = if !o.stderr.is_empty() { String::from_utf8_lossy(&o.stderr).into_owned() } else { String::from_utf8_lossy(&o.stdout).into_owned() };
                let ultima = texto.trim().lines().last().map(|s| s.to_string());
                (ok, if ok { None } else { ultima })
            }
            Err(e) => (false, Some(e.to_string())),
        };
        if ok {
            crate::cli::out(&format!("✔ Extensão da GALO instalada no {}.\n", nome));
        } else {
            falhas += 1;
            match detalhe {
                Some(d) => crate::cli::out(&format!("✘ Não foi possível instalar no {}: {}\n", nome, d)),
                None => crate::cli::out(&format!("✘ Não foi possível instalar no {}.\n", nome)),
            }
        }
        crate::cli::flush_out();
    }
    if falhas < editores.len() {
        crate::cli::out("Abra (ou recarregue) o editor: os arquivos .galo já aparecem com cores e verificação de erros.\n");
    }
    if falhas > 0 {
        1
    } else {
        0
    }
}
