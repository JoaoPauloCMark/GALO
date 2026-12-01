//! Instalador gráfico da GALO para Linux.
//!
//!   galo-instalador                         abre a janela
//!   galo-instalador --sem-interface [--pasta P] [--sem-path] [--sem-arquivos] [--sem-editores]
//!   galo-instalador --desinstalar           remove a instalação (sem janela)
//!   galo-instalador --captura PASTA         grava as telas em PNG (documentação e testes)
//!
//! O executável distribuído leva os arquivos da GALO anexados ao final (veja instalacao.rs).

mod instalacao;

use eframe::egui;
use egui::{Color32, CornerRadius, RichText, Stroke, Vec2};
use instalacao::{Existente, Opcoes, Relatorio};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

// cores do galinho (as mesmas do ícone e do site)
const ESCURO: Color32 = Color32::from_rgb(0x1c, 0x19, 0x17);
const CREME: Color32 = Color32::from_rgb(0xff, 0xf7, 0xed);
const FUNDO: Color32 = Color32::from_rgb(0xff, 0xfc, 0xf7);
const CRISTA: Color32 = Color32::from_rgb(0xf4, 0x3f, 0x5e);
const BICO: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);
const TEXTO: Color32 = Color32::from_rgb(0x29, 0x25, 0x24);
const SUAVE: Color32 = Color32::from_rgb(0x78, 0x71, 0x6c);
const VERDE: Color32 = Color32::from_rgb(0x16, 0xa3, 0x4a);
const SITE: &str = "https://joaopaulocmark.github.io/GALO/";

const ICONE_PNG: &[u8] = include_bytes!("../recursos/galo-320.png");
// Nunito (SIL Open Font License 1.1, recursos/OFL-nunito.txt)
const FONTE_TEXTO: &[u8] = include_bytes!("../recursos/nunito-400.ttf");
const FONTE_NEGRITO: &[u8] = include_bytes!("../recursos/nunito-800.ttf");

fn negrito() -> egui::FontFamily {
    egui::FontFamily::Name("negrito".into())
}

/// Texto em negrito (títulos e botões).
fn forte(texto: impl Into<String>, tamanho: f32) -> RichText {
    RichText::new(texto).family(negrito()).size(tamanho)
}
const LICENCA: &str = include_str!("../../../LICENSE");

#[derive(Clone)]
enum Tela {
    Inicio,
    Licenca,
    Trabalhando { desinstalando: bool },
    Concluido,
    Desinstalado,
    Existente(Existente),
    Erro(String),
}

#[derive(Default)]
struct Progresso {
    fracao: f32,
    etapa: String,
    fim: Option<Result<Option<Relatorio>, String>>,
}

struct App {
    tela: Tela,
    pasta: String,
    path: bool,
    arquivos: bool,
    editores: bool,
    editores_achados: Vec<&'static str>,
    versao: String,
    icone: egui::TextureHandle,
    progresso: Arc<Mutex<Progresso>>,
    relatorio: Option<Relatorio>,
    /// modo --captura: (pasta, telas que faltam, quadros na tela atual)
    captura: Option<(PathBuf, Vec<(String, Tela)>, u32)>,
    captura_pendente: Arc<Mutex<u32>>,
}

fn decodificar_png(dados: &[u8]) -> (Vec<u8>, u32, u32) {
    let mut dec = png::Decoder::new(std::io::Cursor::new(dados));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut leitor = dec.read_info().expect("ícone PNG inválido");
    let mut buf = vec![0; leitor.output_buffer_size().expect("ícone grande demais")];
    let info = leitor.next_frame(&mut buf).expect("ícone PNG inválido");
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => panic!("ícone PNG precisa ser RGB ou RGBA"),
    };
    (rgba, info.width, info.height)
}

fn salvar_png(caminho: &std::path::Path, img: &egui::ColorImage) {
    let arquivo = std::fs::File::create(caminho).expect("não foi possível gravar a captura");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(arquivo), img.resolution()[0] as u32, img.resolution()[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().expect("PNG");
    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&bytes).expect("PNG");
}

impl App {
    fn novo(cc: &eframe::CreationContext<'_>, captura: Option<PathBuf>) -> Self {
        estilo(&cc.egui_ctx);
        let (rgba, w, h) = decodificar_png(ICONE_PNG);
        let icone = cc.egui_ctx.load_texture(
            "galo",
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba),
            egui::TextureOptions::LINEAR,
        );
        let versao = instalacao::ler_pacote()
            .map(|a| instalacao::versao_do_pacote(&a))
            .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());
        let existente = if captura.is_some() { None } else { instalacao::instalacao_existente() };
        let pasta = existente
            .as_ref()
            .map(|e| e.pasta.clone())
            .unwrap_or_else(instalacao::pasta_padrao)
            .to_string_lossy()
            .into_owned();
        let mut app = App {
            tela: match existente {
                Some(e) => Tela::Existente(e),
                None => Tela::Inicio,
            },
            pasta,
            path: true,
            arquivos: true,
            editores: true,
            editores_achados: instalacao::editores_encontrados(),
            versao,
            icone,
            progresso: Arc::new(Mutex::new(Progresso::default())),
            relatorio: None,
            captura: None,
            captura_pendente: Arc::new(Mutex::new(0)),
        };
        if let Some(pasta) = captura {
            // telas de exemplo, sem instalar nada
            app.pasta = "/home/ana/.local/share/galo".into();
            app.editores_achados = vec!["VS Code", "Cursor"];
            app.relatorio = Some(Relatorio {
                pasta: PathBuf::from(&app.pasta),
                versao: app.versao.clone(),
                editores: vec![(true, "Extensão da GALO instalada no VS Code.".into()), (true, "Extensão da GALO instalada no Cursor.".into())],
                abrir_terminal_novo: true,
            });
            {
                let mut p = app.progresso.lock().unwrap();
                p.fracao = 0.55;
                p.etapa = "Registrando os arquivos .galo…".into();
            }
            let existente = Existente { pasta: PathBuf::from(&app.pasta), versao: app.versao.clone() };
            let telas = vec![
                ("1-inicio".to_string(), Tela::Inicio),
                ("2-instalando".to_string(), Tela::Trabalhando { desinstalando: false }),
                ("3-concluido".to_string(), Tela::Concluido),
                ("4-ja-instalada".to_string(), Tela::Existente(existente)),
                ("5-licenca".to_string(), Tela::Licenca),
            ];
            app.tela = telas[0].1.clone();
            app.captura = Some((pasta, telas, 0));
        }
        app
    }

    fn iniciar(&mut self, ctx: &egui::Context, desinstalar: Option<PathBuf>) {
        let op = Opcoes {
            pasta: instalacao::normalizar_pasta(&PathBuf::from(self.pasta.trim())),
            path: self.path,
            arquivos: self.arquivos,
            editores: self.editores,
        };
        *self.progresso.lock().unwrap() = Progresso { fracao: 0.0, etapa: "Começando…".into(), fim: None };
        self.tela = Tela::Trabalhando { desinstalando: desinstalar.is_some() };
        let progresso = self.progresso.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let avisar = |f: f32, etapa: &str| {
                let mut p = progresso.lock().unwrap();
                p.fracao = f;
                p.etapa = etapa.to_string();
                ctx.request_repaint();
            };
            let r = match desinstalar {
                Some(pasta) => instalacao::desinstalar(&pasta, &avisar).map(|_| None),
                None => instalacao::instalar(&op, &avisar).map(Some),
            };
            progresso.lock().unwrap().fim = Some(r);
            ctx.request_repaint();
        });
    }
}

fn estilo(ctx: &egui::Context) {
    let mut fontes = egui::FontDefinitions::default();
    fontes.font_data.insert("nunito".into(), Arc::new(egui::FontData::from_static(FONTE_TEXTO)));
    fontes.font_data.insert("nunito-negrito".into(), Arc::new(egui::FontData::from_static(FONTE_NEGRITO)));
    let reserva = fontes.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    fontes.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "nunito".into());
    let mut negr = vec!["nunito-negrito".to_string()];
    negr.extend(reserva);
    fontes.families.insert(negrito(), negr);
    ctx.set_fonts(fontes);
    ctx.set_visuals(egui::Visuals::light());
    ctx.global_style_mut(|s| {
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles.insert(TextStyle::Heading, FontId::new(26.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(15.0, FontFamily::Monospace));
        s.spacing.item_spacing = Vec2::new(10.0, 7.0);
        s.spacing.button_padding = Vec2::new(16.0, 8.0);
        s.spacing.interact_size.y = 24.0;
        s.visuals.panel_fill = FUNDO;
        s.visuals.window_fill = FUNDO;
        s.visuals.override_text_color = Some(TEXTO);
        s.visuals.hyperlink_color = CRISTA;
        s.visuals.selection.bg_fill = CRISTA.gamma_multiply(0.35);
        s.visuals.selection.stroke = Stroke::new(1.5, CRISTA);
        s.visuals.extreme_bg_color = Color32::WHITE; // fundo das caixas de texto
        let r = CornerRadius::same(8);
        for w in [&mut s.visuals.widgets.inactive, &mut s.visuals.widgets.hovered, &mut s.visuals.widgets.active, &mut s.visuals.widgets.noninteractive] {
            w.corner_radius = r;
        }
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xf5, 0xef, 0xe6);
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xe7, 0xe0, 0xd5));
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xef, 0xe6, 0xda);
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BICO);
        s.visuals.widgets.active.bg_stroke = Stroke::new(1.5, CRISTA);
    });
}

/// Título de página.
fn forte_t(texto: impl Into<String>) -> RichText {
    forte(texto, 25.0)
}

fn botao_principal(ui: &mut egui::Ui, texto: &str) -> egui::Response {
    ui.add(
        egui::Button::new(forte(texto, 15.5).color(Color32::WHITE))
            .fill(CRISTA)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(9))
            .min_size(Vec2::new(128.0, 38.0)),
    )
}

fn botao(ui: &mut egui::Ui, texto: &str) -> egui::Response {
    ui.add(egui::Button::new(forte(texto, 15.0).color(TEXTO)).corner_radius(CornerRadius::same(9)).min_size(Vec2::new(100.0, 38.0)))
}

fn opcao(ui: &mut egui::Ui, valor: &mut bool, titulo: &str, detalhe: &str) {
    ui.checkbox(valor, forte(titulo, 15.0));
    egui::Frame::new().inner_margin(egui::Margin { left: 28, right: 0, top: -6, bottom: 4 }).show(ui, |ui| {
        ui.label(RichText::new(detalhe).small().color(SUAVE));
    });
}

/// Marca desenhada (as fontes nem sempre têm ✔): círculo verde com visto, ou ponto cinza.
fn marca(ui: &mut egui::Ui, ok: bool, raio: f32) {
    let (r, p) = ui.allocate_painter(Vec2::splat(raio * 2.0 + 2.0), egui::Sense::hover());
    let c = r.rect.center();
    if ok {
        p.circle_filled(c, raio, VERDE);
        let s = Stroke::new(raio * 0.2, Color32::WHITE);
        let k = raio / 16.0;
        p.line_segment([c + Vec2::new(-7.0, 0.5) * k, c + Vec2::new(-2.0, 5.5) * k], s);
        p.line_segment([c + Vec2::new(-2.0, 5.5) * k, c + Vec2::new(8.0, -5.5) * k], s);
    } else {
        p.circle_filled(c, raio * 0.45, SUAVE);
    }
}

/// Barra de botões no rodapé, alinhada à direita.
fn rodape(ui: &mut egui::Ui, conteudo: impl FnOnce(&mut egui::Ui)) {
    egui::Panel::bottom("rodape")
        .frame(egui::Frame::new().fill(FUNDO).inner_margin(egui::Margin { left: 28, right: 28, top: 10, bottom: 20 }))
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), conteudo);
        });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // fim do trabalho em segundo plano
        let fim = self.progresso.lock().unwrap().fim.take();
        if let Some(r) = fim {
            match r {
                Ok(Some(rel)) => {
                    self.relatorio = Some(rel);
                    self.tela = Tela::Concluido;
                }
                Ok(None) => self.tela = Tela::Desinstalado,
                Err(e) => self.tela = Tela::Erro(e),
            }
        }

        // lateral escura com o galinho
        egui::Panel::left("galinho")
            .exact_size(236.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(ESCURO).inner_margin(egui::Margin::same(24)))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(34.0);
                    ui.add(egui::Image::from_texture(egui::load::SizedTexture::new(self.icone.id(), Vec2::splat(148.0))));
                    ui.add_space(14.0);
                    ui.label(forte("GALO", 42.0).color(CREME));
                    ui.label(RichText::new(format!("versão {}", self.versao)).size(14.0).color(Color32::from_gray(170)));
                    ui.add_space(18.0);
                    ui.label(RichText::new("Programe em português").size(16.0).color(CRISTA));
                });
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Código aberto · licença MIT").size(12.0).color(Color32::from_gray(140)));
                });
            });

        let tela = self.tela.clone();
        match tela {
            Tela::Inicio => self.tela_inicio(ui, &ctx),
            Tela::Licenca => {
                rodape(ui, |ui| {
                    if botao_principal(ui, "Voltar").clicked() {
                        self.tela = Tela::Inicio;
                    }
                });
                conteudo(ui, |ui| {
                    ui.heading(forte_t("Licença").strong());
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(RichText::new(LICENCA).monospace().size(12.5));
                    });
                });
            }
            Tela::Trabalhando { desinstalando } => {
                let (fracao, etapa) = {
                    let p = self.progresso.lock().unwrap();
                    (p.fracao, p.etapa.clone())
                };
                conteudo(ui, |ui| {
                    ui.add_space(70.0);
                    ui.heading(forte_t(if desinstalando { "Removendo a GALO…" } else { "Instalando a GALO…" }).strong());
                    ui.add_space(18.0);
                    ui.add(egui::ProgressBar::new(fracao).fill(CRISTA).desired_height(14.0).corner_radius(CornerRadius::same(7)));
                    ui.add_space(8.0);
                    ui.label(RichText::new(etapa).color(SUAVE));
                });
            }
            Tela::Concluido => self.tela_concluido(ui, &ctx),
            Tela::Desinstalado => {
                rodape(ui, |ui| {
                    if botao_principal(ui, "Fechar").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                conteudo(ui, |ui| {
                    ui.add_space(60.0);
                    ui.heading(forte_t("A GALO foi removida").strong());
                    ui.add_space(8.0);
                    ui.label("O comando galo, os atalhos e o registro dos arquivos .galo saíram do computador.");
                    ui.label(RichText::new("A extensão continua nos editores; ela pode ser removida pelo próprio editor.").color(SUAVE));
                });
            }
            Tela::Existente(e) => {
                rodape(ui, |ui| {
                    if botao_principal(ui, "Reinstalar").clicked() {
                        self.tela = Tela::Inicio;
                    }
                    if botao(ui, "Desinstalar").clicked() {
                        self.iniciar(&ctx, Some(e.pasta.clone()));
                    }
                    if botao(ui, "Fechar").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                conteudo(ui, |ui| {
                    ui.add_space(40.0);
                    ui.heading(forte_t("A GALO já está instalada").strong());
                    ui.add_space(10.0);
                    ui.label(format!("Versão {} em:", e.versao));
                    caixa_de_codigo(ui, &e.pasta.to_string_lossy());
                    ui.add_space(10.0);
                    ui.label(format!(
                        "Reinstalar coloca a versão {} por cima (dá para mudar a pasta e as opções). Desinstalar remove o comando galo, os atalhos e o registro dos arquivos .galo.",
                        self.versao
                    ));
                });
            }
            Tela::Erro(msg) => {
                rodape(ui, |ui| {
                    if botao_principal(ui, "Fechar").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if botao(ui, "Tentar de novo").clicked() {
                        self.tela = Tela::Inicio;
                    }
                });
                conteudo(ui, |ui| {
                    ui.add_space(50.0);
                    ui.heading(forte_t("Não foi possível concluir").strong().color(CRISTA));
                    ui.add_space(10.0);
                    let mut m = msg.clone();
                    if let Some(c) = m.get_mut(0..1) {
                        c.make_ascii_uppercase();
                    }
                    ui.label(m);
                });
            }
        }

        if matches!(self.tela, Tela::Trabalhando { .. }) {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        self.passo_da_captura(&ctx);
    }
}

fn conteudo(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui)) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(FUNDO).inner_margin(egui::Margin { left: 30, right: 30, top: 28, bottom: 8 }))
        .show(ui, f);
}

fn caixa_de_codigo(ui: &mut egui::Ui, texto: &str) {
    egui::Frame::new()
        .fill(Color32::from_rgb(0xf3, 0xec, 0xe2))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.label(RichText::new(texto).monospace().color(ESCURO));
        });
}

impl App {
    fn tela_inicio(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let root = instalacao::como_root();
        let mut instalar = false;
        rodape(ui, |ui| {
            ui.add_enabled_ui(!root && !self.pasta.trim().is_empty(), |ui| {
                if botao_principal(ui, "Instalar").clicked() {
                    instalar = true;
                }
            });
            if botao(ui, "Cancelar").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        conteudo(ui, |ui| {
            ui.heading(forte_t("Instalar a GALO").strong());
            ui.add_space(2.0);
            ui.label(RichText::new("A linguagem de programação em português. Leva só um minuto e não precisa de senha de administrador.").color(SUAVE));
            ui.add_space(10.0);

            ui.label(forte("Pasta de instalação", 15.0));
            ui.horizontal(|ui| {
                let largura = ui.available_width() - 112.0;
                ui.add(egui::TextEdit::singleline(&mut self.pasta).desired_width(largura).margin(egui::Margin::symmetric(8, 7)));
                if botao(ui, "Escolher…").clicked() {
                    let inicio = PathBuf::from(self.pasta.trim());
                    let mut dialogo = rfd::FileDialog::new().set_title("Onde instalar a GALO?");
                    if let Some(p) = inicio.parent().filter(|p| p.is_dir()) {
                        dialogo = dialogo.set_directory(p);
                    }
                    if let Some(escolhida) = dialogo.pick_folder() {
                        self.pasta = instalacao::normalizar_pasta(&escolhida).to_string_lossy().into_owned();
                    }
                }
            });
            ui.add_space(10.0);

            opcao(ui, &mut self.path, "Usar o comando galo em qualquer terminal", "Coloca o galo no PATH (em ~/.local/bin).");
            opcao(ui, &mut self.arquivos, "Abrir arquivos .galo com a GALO", "Ícone do galinho e \"Abrir com GALO\" no gerenciador de arquivos.");
            let editores = if self.editores_achados.is_empty() {
                "Nenhum editor encontrado agora (VS Code, Cursor, VSCodium); dá para instalar depois com: galo extensao".to_string()
            } else {
                format!("Cores, autocompletar e erros enquanto digita. Encontrados: {}.", self.editores_achados.join(", "))
            };
            opcao(ui, &mut self.editores, "Instalar a extensão nos editores de código", &editores);

            ui.add_space(6.0);
            if root {
                ui.label(RichText::new("Abra o instalador sem sudo: a GALO é instalada para o seu usuário.").color(CRISTA));
            } else if ui.link(RichText::new("Ao instalar, você concorda com a licença MIT (ler)").small().color(CRISTA)).clicked() {
                self.tela = Tela::Licenca;
            }
        });
        if instalar {
            self.iniciar(ctx, None);
        }
    }

    fn tela_concluido(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        rodape(ui, |ui| {
            if botao_principal(ui, "Concluir").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if botao(ui, "Conhecer a GALO").clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(SITE));
            }
        });
        let Some(rel) = &self.relatorio else { return };
        conteudo(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                marca(ui, true, 16.0);
                ui.heading(forte_t("A GALO está instalada!").strong());
            });
            ui.add_space(8.0);
            ui.label(if rel.abrir_terminal_novo {
                "Abra um terminal novo e experimente:"
            } else {
                "Abra um terminal e experimente:"
            });
            caixa_de_codigo(ui, "galo repl\ngalo executar programa.galo");
            ui.add_space(6.0);
            for (ok, linha) in &rel.editores {
                ui.horizontal(|ui| {
                    marca(ui, *ok, 8.0);
                    ui.label(RichText::new(linha).small());
                });
            }
            ui.add_space(4.0);
            ui.label(RichText::new(format!("Instalada em {}", rel.pasta.display())).small().color(SUAVE));
            ui.label(RichText::new("Para desinstalar, abra este instalador de novo.").small().color(SUAVE));
        });
    }

    fn passo_da_captura(&mut self, ctx: &egui::Context) {
        let Some((pasta, telas, quadros)) = &mut self.captura else { return };
        // 0 = nada pendente, 1 = esperando o retrato, 2 = retrato gravado
        let estado = *self.captura_pendente.lock().unwrap();
        if estado == 1 {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            return;
        }
        if estado == 2 {
            *self.captura_pendente.lock().unwrap() = 0;
            telas.remove(0);
            *quadros = 0;
            match telas.first() {
                Some((_, proxima)) => self.tela = proxima.clone(),
                None => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }
        *quadros += 1;
        if *quadros < 8 {
            ctx.request_repaint();
            return;
        }
        let arquivo = pasta.join(format!("{}.png", telas[0].0));
        let pendente = self.captura_pendente.clone();
        *pendente.lock().unwrap() = 1;
        let ctx2 = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
            salvar_png(&arquivo, &img);
            *pendente.lock().unwrap() = 2;
            ctx2.request_repaint();
        })));
    }
}

fn sem_interface(args: &[String]) -> i32 {
    let tem = |f: &str| args.iter().any(|a| a == f);
    let valor = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let progresso = |_: f32, etapa: &str| println!("{}", etapa);
    if tem("--desinstalar") {
        let Some(e) = instalacao::instalacao_existente() else {
            println!("A GALO não está instalada por este instalador.");
            return 0;
        };
        return match instalacao::desinstalar(&e.pasta, &progresso) {
            Ok(()) => 0,
            Err(m) => {
                eprintln!("Erro: {}", m);
                1
            }
        };
    }
    let pasta = valor("--pasta").map(|p| instalacao::normalizar_pasta(&PathBuf::from(p))).unwrap_or_else(instalacao::pasta_padrao);
    let op = Opcoes { pasta, path: !tem("--sem-path"), arquivos: !tem("--sem-arquivos"), editores: !tem("--sem-editores") };
    match instalacao::instalar(&op, &progresso) {
        Ok(r) => {
            println!("GALO {} instalada em {}", r.versao, r.pasta.display());
            for (_, l) in &r.editores {
                println!("  {}", l);
            }
            if r.abrir_terminal_novo {
                println!("Abra um terminal novo e experimente: galo repl");
            }
            0
        }
        Err(m) => {
            eprintln!("Erro: {}", m);
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--sem-interface" || a == "--desinstalar") {
        std::process::exit(sem_interface(&args));
    }
    if args.iter().any(|a| a == "--ajuda" || a == "-h" || a == "--help") {
        println!("Instalador da GALO.\n  galo-instalador                    abre a janela\n  galo-instalador --sem-interface    instala pelo terminal [--pasta P] [--sem-path] [--sem-arquivos] [--sem-editores]\n  galo-instalador --desinstalar      remove a instalação");
        return;
    }
    let captura = args.iter().position(|a| a == "--captura").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    if let Some(p) = &captura {
        let _ = std::fs::create_dir_all(p);
    }
    let (rgba, w, h) = decodificar_png(ICONE_PNG);
    let opcoes = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Instalar a GALO")
            .with_app_id("io.github.joaopaulocmark.galo-instalador")
            .with_inner_size([780.0, 540.0])
            .with_resizable(false)
            .with_icon(egui::IconData { rgba, width: w, height: h }),
        ..Default::default()
    };
    // sem OpenGL (máquina virtual sem aceleração, sessão remota...) a janela pode não abrir:
    // em vez de fechar com um erro do sistema, explica como instalar pelo terminal
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        eframe::run_native("Instalar a GALO", opcoes, Box::new(move |cc| Ok(Box::new(App::novo(cc, captura)))))
            .map_err(|e| e.to_string())
    }));
    let erro = match r {
        Ok(Ok(())) => return,
        Ok(Err(e)) => e,
        Err(p) => p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_else(|| "erro inesperado".into()),
    };
    eprintln!(
        "Não foi possível abrir a janela do instalador ({}).\nPara instalar pelo terminal: ./GALO-Instalador-Linux --sem-interface",
        erro
    );
    std::process::exit(1);
}
