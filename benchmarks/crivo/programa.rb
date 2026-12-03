# crivo de Eratóstenes: quantos primos até N (lista de booleanos)
def crivo(n)
  primo = Array.new(n + 1, true)
  quantos = 0
  i = 2
  while i <= n
    if primo[i]
      quantos += 1
      k = i * i
      while k <= n
        primo[k] = false
        k += i
      end
    end
    i += 1
  end
  quantos
end

puts crivo(2_000_000)
