# binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
def criar(p)
  return [nil, nil] if p == 0

  [criar(p - 1), criar(p - 1)]
end

def conferir(a)
  esq, dir = a
  return 1 if esq.nil?

  1 + conferir(esq) + conferir(dir)
end

def main(n)
  mínima = 4
  máxima = [mínima + 2, n].max
  puts "esticada de profundidade #{máxima + 1}: #{conferir(criar(máxima + 1))}"
  longa = criar(máxima)
  mínima.step(máxima, 2) do |p|
    vezes = 2**(máxima - p + mínima)
    total = 0
    vezes.times { total += conferir(criar(p)) }
    puts "#{vezes} árvores de profundidade #{p}: #{total}"
  end
  puts "longa de profundidade #{máxima}: #{conferir(longa)}"
end

main(14)
