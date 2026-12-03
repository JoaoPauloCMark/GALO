# palavras: conta palavras de um texto (dividir texto e mapa de contagem)
IM = 139_968
IA = 3877
IC = 29_573

def gerar_texto(n)
  partes = []
  semente = 42
  n.times do
    semente = (semente * IA + IC) % IM
    partes << "p#{semente % 2000}"
  end
  partes.join(" ")
end

def contar_palavras(texto)
  contagem = Hash.new(0)
  texto.split(" ").each { |palavra| contagem[palavra] += 1 }
  contagem
end

contagem = contar_palavras(gerar_texto(300_000))
ordem = contagem.keys.sort_by { |p| [-contagem[p], p] }
ordem.first(5).each { |palavra| puts "#{palavra} #{contagem[palavra]}" }
puts contagem.size
