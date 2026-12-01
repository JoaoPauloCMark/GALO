//! A instalação em si (Linux, só para o usuário, sem root): copia os arquivos para a pasta
//! escolhida, põe o comando `galo` no PATH, registra os arquivos .galo no sistema e instala a
//! extensão nos editores. Tudo o que é criado fica anotado em `instalacao.txt`, dentro da pasta,
//! para a desinstalação desfazer exatamente o mesmo.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Fim do executável do instalador: [conteúdo .tar.gz][tamanho u64 LE][MARCA].
const MARCA: &[u8; 8] = b"GALOINS1";
const INICIO_BLOCO: &str = "# >>> GALO >>>";
const FIM_BLOCO: &str = "# <<< GALO <<<";

#[derive(Clone)]
pub struct Opcoes {
    pub pasta: PathBuf,
    pub path: bool,
    pub arquivos: bool,
    pub editores: bool,
}

/// Uma instalação existente (lida de instalacao.txt).
#[derive(Clone, Debug)]
pub struct Existente {
    pub pasta: PathBuf,
    pub versao: String,
}

pub fn casa() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn dados() -> PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => casa().join(".local/share"),
    }
}

fn pasta_bin() -> PathBuf {
    casa().join(".local/bin")
}

pub fn pasta_padrao() -> PathBuf {
    dados().join("galo")
}

/// Arquivo que aponta para a pasta da instalação (que pode ser qualquer uma).
fn ponteiro() -> PathBuf {
    dados().join("galo-instalacao")
}

/// Rodando como root? (a GALO é instalada para o usuário; com sudo iria para a pasta do root)
pub fn como_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::metadata("/proc/self").map(|m| m.uid() == 0).unwrap_or(false)
}

/// "Escolher pasta": se a pasta escolhida não se chama galo, a instalação vai para uma subpasta
/// galo dentro dela (nada de espalhar arquivos na pasta pessoal, por exemplo).
pub fn normalizar_pasta(escolhida: &Path) -> PathBuf {
    match escolhida.file_name() {
        Some(n) if n.to_string_lossy().eq_ignore_ascii_case("galo") => escolhida.to_path_buf(),
        _ => escolhida.join("galo"),
    }
}

// ------------------------------------------------------------------ conteúdo embutido

/// Os arquivos que o instalador carrega: anexados ao final do próprio executável
/// (ou, para testes, num .tar.gz indicado em GALO_INSTALADOR_PACOTE).
pub fn ler_pacote() -> Result<BTreeMap<String, Vec<u8>>, String> {
    let bruto = match std::env::var_os("GALO_INSTALADOR_PACOTE") {
        Some(p) => fs::read(&p).map_err(|e| format!("não foi possível ler {}: {}", PathBuf::from(&p).display(), e))?,
        None => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let tudo = fs::read(&exe).map_err(|e| format!("não foi possível ler o instalador: {}", e))?;
            if tudo.len() < 16 || &tudo[tudo.len() - 8..] != MARCA {
                return Err("este instalador está incompleto (não traz os arquivos da GALO). Baixe de novo.".into());
            }
            let mut n = [0u8; 8];
            n.copy_from_slice(&tudo[tudo.len() - 16..tudo.len() - 8]);
            let n = u64::from_le_bytes(n) as usize;
            if n > tudo.len() - 16 {
                return Err("o instalador está corrompido. Baixe de novo.".into());
            }
            tudo[tudo.len() - 16 - n..tudo.len() - 16].to_vec()
        }
    };
    let mut arquivos = BTreeMap::new();
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(&bruto[..]));
    for entrada in tar.entries().map_err(|e| format!("pacote inválido: {}", e))? {
        let mut entrada = entrada.map_err(|e| format!("pacote inválido: {}", e))?;
        if !entrada.header().entry_type().is_file() {
            continue;
        }
        let nome = entrada.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        let mut dados = Vec::new();
        entrada.read_to_end(&mut dados).map_err(|e| format!("pacote inválido: {}", e))?;
        arquivos.insert(nome, dados);
    }
    for necessario in ["galo", "galo.vsix", "LICENSE", "galo.svg", "galo.xml", "galo.desktop"] {
        if !arquivos.contains_key(necessario) {
            return Err(format!("o pacote do instalador não traz '{}'", necessario));
        }
    }
    Ok(arquivos)
}

pub fn versao_do_pacote(arquivos: &BTreeMap<String, Vec<u8>>) -> String {
    arquivos
        .get("versao")
        .map(|v| String::from_utf8_lossy(v).trim().to_string())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

// ------------------------------------------------------------------ registro da instalação

pub fn instalacao_existente() -> Option<Existente> {
    let pasta = PathBuf::from(fs::read_to_string(ponteiro()).ok()?.trim());
    let registro = ler_registro(&pasta)?;
    Some(Existente { versao: registro.get("versao").cloned().unwrap_or_default(), pasta })
}

fn ler_registro(pasta: &Path) -> Option<BTreeMap<String, String>> {
    let texto = fs::read_to_string(pasta.join("instalacao.txt")).ok()?;
    let mut m = BTreeMap::new();
    for linha in texto.lines() {
        if let Some((k, v)) = linha.split_once('=') {
            m.entry(k.trim().to_string())
                .and_modify(|x: &mut String| {
                    x.push('\n');
                    x.push_str(v.trim());
                })
                .or_insert_with(|| v.trim().to_string());
        }
    }
    Some(m)
}

// ------------------------------------------------------------------ instalar

fn escrever(caminho: &Path, conteudo: &[u8], executavel: bool) -> Result<(), String> {
    if let Some(p) = caminho.parent() {
        fs::create_dir_all(p).map_err(|e| format!("não foi possível criar {}: {}", p.display(), e))?;
    }
    // grava ao lado e troca de nome: substitui até um `galo` que esteja rodando
    let temporario = caminho.with_extension("novo-galo");
    fs::write(&temporario, conteudo).map_err(|e| format!("não foi possível gravar {}: {}", caminho.display(), e))?;
    let modo = if executavel { 0o755 } else { 0o644 };
    fs::set_permissions(&temporario, fs::Permissions::from_mode(modo)).map_err(|e| e.to_string())?;
    fs::rename(&temporario, caminho).map_err(|e| format!("não foi possível gravar {}: {}", caminho.display(), e))
}

fn rodar_se_existir(comando: &str, args: &[&str]) {
    let _ = Command::new(comando).args(args).output();
}

fn atualizar_caches() {
    let d = dados();
    rodar_se_existir("update-mime-database", &[&d.join("mime").to_string_lossy()]);
    rodar_se_existir("update-desktop-database", &[&d.join("applications").to_string_lossy()]);
    rodar_se_existir("gtk-update-icon-cache", &["-q", "-t", &d.join("icons/hicolor").to_string_lossy()]);
}

fn path_contem(pasta: &Path) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|x| x == pasta))
        .unwrap_or(false)
}

/// Acrescenta (ou troca) o bloco da GALO num arquivo de configuração do shell.
fn bloco_no_shell(arquivo: &Path, bloco: Option<&str>) -> Result<bool, String> {
    let atual = fs::read_to_string(arquivo).unwrap_or_default();
    // tira o bloco (e a linha em branco que a instalação pôs antes dele)
    let mut linhas: Vec<&str> = Vec::new();
    let mut dentro = false;
    for linha in atual.lines() {
        if linha.trim() == INICIO_BLOCO {
            dentro = true;
            if linhas.last() == Some(&"") {
                linhas.pop();
            }
            continue;
        }
        if linha.trim() == FIM_BLOCO {
            dentro = false;
            continue;
        }
        if !dentro {
            linhas.push(linha);
        }
    }
    let mut limpo = linhas.join("\n");
    if !linhas.is_empty() {
        limpo.push('\n');
    }
    let novo = match bloco {
        Some(b) => {
            let mut s = limpo.trim_end().to_string();
            if !s.is_empty() {
                s.push_str("\n\n");
            }
            s.push_str(&format!("{}\n{}\n{}\n", INICIO_BLOCO, b, FIM_BLOCO));
            s
        }
        None => limpo,
    };
    if novo == atual {
        return Ok(false);
    }
    if bloco.is_none() && !arquivo.exists() {
        return Ok(false);
    }
    if bloco.is_none() && novo.trim().is_empty() {
        // o arquivo só tinha o bloco da GALO (foi a instalação que o criou)
        fs::remove_file(arquivo).map_err(|e| format!("não foi possível alterar {}: {}", arquivo.display(), e))?;
        return Ok(true);
    }
    fs::write(arquivo, novo).map_err(|e| format!("não foi possível alterar {}: {}", arquivo.display(), e))?;
    Ok(true)
}

/// Resultado de uma instalação, para a tela final.
pub struct Relatorio {
    pub pasta: PathBuf,
    pub versao: String,
    /// Linhas sobre a extensão ("Instalada no Cursor", "Nenhum editor encontrado"...).
    pub editores: Vec<(bool, String)>,
    /// O terminal só enxerga o comando depois de aberto de novo.
    pub abrir_terminal_novo: bool,
}

pub fn instalar(op: &Opcoes, progresso: &dyn Fn(f32, &str)) -> Result<Relatorio, String> {
    if como_root() {
        return Err("rode o instalador sem sudo: a GALO é instalada só para o seu usuário, sem precisar de administrador.".into());
    }
    progresso(0.05, "Lendo os arquivos da GALO…");
    let arquivos = ler_pacote()?;
    let versao = versao_do_pacote(&arquivos);
    let pasta = op.pasta.clone();
    let mut criados: Vec<PathBuf> = Vec::new();

    // a instalação anterior (em qualquer pasta) é desfeita antes: o registro novo descreve
    // exatamente o que esta instalação criou
    if let Some(antiga) = instalacao_existente() {
        progresso(0.1, "Removendo a instalação anterior…");
        desinstalar(&antiga.pasta, &|_, _| {})?;
    }

    progresso(0.2, "Copiando o comando galo…");
    let comando = pasta.join("bin").join("galo");
    escrever(&comando, &arquivos["galo"], true)?;
    for (nome, destino) in [("galo.vsix", "galo.vsix"), ("LICENSE", "LICENSE"), ("galo.svg", "galo.svg")] {
        escrever(&pasta.join(destino), &arquivos[nome], false)?;
    }

    let mut bloco_path = false;
    let mut abrir_terminal_novo = false;
    if op.path {
        progresso(0.4, "Colocando o comando galo no PATH…");
        let link = pasta_bin().join("galo");
        fs::create_dir_all(pasta_bin()).map_err(|e| e.to_string())?;
        if fs::symlink_metadata(&link).is_ok() {
            fs::remove_file(&link).map_err(|e| format!("não foi possível substituir {}: {}", link.display(), e))?;
        }
        std::os::unix::fs::symlink(&comando, &link).map_err(|e| format!("não foi possível criar {}: {}", link.display(), e))?;
        criados.push(link);
        if !path_contem(&pasta_bin()) {
            let b = match pasta_bin().strip_prefix(casa()) {
                Ok(resto) => format!("$HOME/{}", resto.display()),
                Err(_) => pasta_bin().to_string_lossy().into_owned(),
            };
            let linha = format!("case \":$PATH:\" in *\":{b}:\"*) ;; *) export PATH=\"{b}:$PATH\" ;; esac");
            // o .bashrc vale para cada terminal novo; .profile e .zshrc só se já existirem
            for nome in [".bashrc", ".profile", ".zshrc"] {
                let arq = casa().join(nome);
                if nome != ".bashrc" && !arq.exists() {
                    continue;
                }
                bloco_no_shell(&arq, Some(&linha))?;
            }
            bloco_path = true;
            abrir_terminal_novo = true;
        }
    }

    if op.arquivos {
        progresso(0.55, "Registrando os arquivos .galo…");
        let d = dados();
        let destinos = [
            (d.join("mime/packages/galo.xml"), "galo.xml"),
            (d.join("icons/hicolor/scalable/apps/galo.svg"), "galo.svg"),
            (d.join("icons/hicolor/scalable/mimetypes/text-x-galo.svg"), "galo.svg"),
            (d.join("icons/hicolor/scalable/mimetypes/application-x-galo-bytecode.svg"), "galo.svg"),
        ];
        for (destino, origem) in destinos {
            escrever(&destino, &arquivos[origem], false)?;
            criados.push(destino);
        }
        let atalho = String::from_utf8_lossy(&arquivos["galo.desktop"]).replace("@GALO@", &comando.to_string_lossy());
        let desktop = d.join("applications/galo.desktop");
        escrever(&desktop, atalho.as_bytes(), false)?;
        criados.push(desktop);
        atualizar_caches();
    }

    progresso(0.7, "Conferindo a instalação…");
    let saida = Command::new(&comando).arg("--versao").output().map_err(|e| format!("o comando galo não pôde ser executado: {}", e))?;
    if !saida.status.success() {
        return Err(format!("o comando galo foi copiado, mas não funcionou: {}", String::from_utf8_lossy(&saida.stderr)));
    }

    let mut editores = Vec::new();
    if op.editores {
        progresso(0.8, "Instalando a extensão nos editores…");
        let r = Command::new(&comando).arg("extensao").env("GALO_SEM_COR", "1").output();
        match r {
            Ok(o) => {
                for linha in String::from_utf8_lossy(&o.stdout).lines() {
                    let l = linha.trim();
                    if let Some(resto) = l.strip_prefix('✔') {
                        editores.push((true, resto.trim().to_string()));
                    } else if let Some(resto) = l.strip_prefix('✘') {
                        editores.push((false, resto.trim().to_string()));
                    } else if l.starts_with("Nenhum editor") {
                        editores.push((false, "Nenhum editor encontrado (VS Code, Cursor, VSCodium, Windsurf). Depois de instalar um, rode: galo extensao".into()));
                    }
                }
            }
            Err(e) => editores.push((false, format!("Não foi possível instalar a extensão: {}", e))),
        }
    }

    progresso(0.95, "Guardando o registro da instalação…");
    let mut registro = format!(
        "versao={}\npasta={}\nbloco_path={}\n",
        versao,
        pasta.display(),
        if bloco_path { "sim" } else { "nao" }
    );
    for c in &criados {
        registro.push_str(&format!("arquivo={}\n", c.display()));
    }
    escrever(&pasta.join("instalacao.txt"), registro.as_bytes(), false)?;
    escrever(&ponteiro(), format!("{}\n", pasta.display()).as_bytes(), false)?;
    progresso(1.0, "Pronto!");
    Ok(Relatorio { pasta, versao, editores, abrir_terminal_novo })
}

// ------------------------------------------------------------------ desinstalar

pub fn desinstalar(pasta: &Path, progresso: &dyn Fn(f32, &str)) -> Result<(), String> {
    progresso(0.1, "Lendo o registro da instalação…");
    let registro = ler_registro(pasta).ok_or_else(|| format!("não encontrei a instalação em {}", pasta.display()))?;
    progresso(0.3, "Removendo os atalhos e o registro dos arquivos .galo…");
    let mut mexeu_em_dados = false;
    if let Some(lista) = registro.get("arquivo") {
        for linha in lista.lines() {
            let c = PathBuf::from(linha);
            if fs::symlink_metadata(&c).is_ok() {
                let _ = fs::remove_file(&c);
                mexeu_em_dados |= c.starts_with(dados());
            }
        }
    }
    if registro.get("bloco_path").map(|s| s == "sim").unwrap_or(false) {
        progresso(0.5, "Tirando o comando galo do PATH…");
        for nome in [".bashrc", ".profile", ".zshrc"] {
            bloco_no_shell(&casa().join(nome), None)?;
        }
    }
    if mexeu_em_dados {
        atualizar_caches();
    }
    progresso(0.7, "Apagando os arquivos…");
    // só o que a instalação colocou: a pasta pode ter sido escolhida pelo usuário
    for relativo in ["bin/galo", "galo.vsix", "LICENSE", "galo.svg", "instalacao.txt"] {
        let _ = fs::remove_file(pasta.join(relativo));
    }
    let _ = fs::remove_dir(pasta.join("bin"));
    let _ = fs::remove_dir(pasta);
    if fs::read_to_string(ponteiro()).map(|p| PathBuf::from(p.trim()) == pasta).unwrap_or(false) {
        let _ = fs::remove_file(ponteiro());
    }
    progresso(1.0, "A GALO foi removida.");
    Ok(())
}

// ------------------------------------------------------------------ editores

/// Editores compatíveis encontrados no PATH (só para mostrar na tela; quem instala é `galo extensao`).
pub fn editores_encontrados() -> Vec<&'static str> {
    let editores = [("VS Code", "code"), ("VS Code Insiders", "code-insiders"), ("Cursor", "cursor"), ("VSCodium", "codium"), ("Windsurf", "windsurf")];
    let caminhos: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    editores
        .iter()
        .filter(|(_, cmd)| caminhos.iter().any(|p| p.join(cmd).is_file()))
        .map(|(nome, _)| *nome)
        .collect()
}
