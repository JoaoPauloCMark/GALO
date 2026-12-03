# k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
IM = 139_968
IA = 3877
IC = 29_573

def gerar_dna(n)
  partes = []
  semente = 42
  n.times do
    semente = (semente * IA + IC) % IM
    partes << "ACGT"[semente * 4 / IM]
  end
  partes.join
end

def frequencias(dna, k)
  contagem = Hash.new(0)
  (dna.length - k + 1).times { |i| contagem[dna[i, k]] += 1 }
  contagem
end

dna = gerar_dna(200_000)
[1, 2].each do |k|
  contagem = frequencias(dna, k)
  total = dna.length - k + 1
  contagem.keys.sort_by { |t| [-contagem[t], t] }.each do |trecho|
    puts "#{trecho} #{contagem[trecho] * 100_000 / total}"
  end
end
%w[GGT GGTA GGTATT GGTATTTTAATT GGTATTTTAATTTATAGT].each do |trecho|
  puts "#{frequencias(dna, trecho.length)[trecho]}\t#{trecho}"
end
