# ordenar: ordena uma lista grande de inteiros
IM = 139_968
IA = 3877
IC = 29_573

def gerar(n)
  numeros = []
  semente = 42
  n.times do
    semente = (semente * IA + IC) % IM
    alto = semente
    semente = (semente * IA + IC) % IM
    numeros << alto * IM + semente
  end
  numeros
end

n = 400_000
ordenados = gerar(n).sort
soma = 0
0.step(n - 1, 1000) do |i|
  soma = (soma + ordenados[i] * (i / 1000 + 1)) % 1_000_000_007
end
puts [ordenados[0], ordenados[n / 2], ordenados[n - 1], soma].join(" ")
