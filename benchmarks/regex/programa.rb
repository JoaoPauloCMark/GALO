# regex: busca e troca com expressões regulares num texto de DNA
IM = 139_968
IA = 3877
IC = 29_573

def gerar_dna(n)
  partes = []
  semente = 42
  n.times do
    semente = (semente * IA + IC) % IM
    partes << "acgt"[semente * 4 / IM]
  end
  partes.join
end

dna = gerar_dna(300_000)
variantes = [
  /agggtaaa|tttaccct/, /[cgt]gggtaaa|tttaccc[acg]/, /a[act]ggtaaa|tttacc[agt]t/,
  /ag[act]gtaaa|tttac[agt]ct/, /agg[act]taaa|ttta[agt]cct/, /aggg[acg]aaa|ttt[cgt]ccct/,
  /agggt[cgt]aa|tt[acg]accct/, /agggta[cgt]a|t[acg]taccct/, /agggtaa[cgt]|[acg]ttaccct/
]
variantes.each { |v| puts "#{v.source} #{dna.scan(v).size}" }
[[/a[cg]t/, "<1>"], [/g[at]c/, "<22>"], [/tt+a/, "-"], [/c(g|t)g/, '\1']].each do |padrao, novo|
  dna = dna.gsub(padrao, novo)
end
puts dna.length
