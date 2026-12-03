# fannkuch-redux: permutações e inversões de prefixos (listas e laços)
def fannkuch(n)
  perm1 = (0...n).to_a
  perm = Array.new(n, 0)
  contagem = Array.new(n, 0)
  máx_viradas = 0
  soma = 0
  num_perm = 0
  r = n
  loop do
    while r != 1
      contagem[r - 1] = r
      r -= 1
    end
    n.times { |i| perm[i] = perm1[i] }
    viradas = 0
    k = perm[0]
    while k != 0
      i = 0
      j = k
      while i < j
        perm[i], perm[j] = perm[j], perm[i]
        i += 1
        j -= 1
      end
      viradas += 1
      k = perm[0]
    end
    máx_viradas = viradas if viradas > máx_viradas
    soma += num_perm.even? ? viradas : -viradas
    loop do
      return [soma, máx_viradas] if r == n

      primeiro = perm1[0]
      r.times { |i| perm1[i] = perm1[i + 1] }
      perm1[r] = primeiro
      contagem[r] -= 1
      break if contagem[r] > 0

      r += 1
    end
    num_perm += 1
  end
end

N = 9
soma, máx_viradas = fannkuch(N)
puts soma
puts "Pfannkuchen(#{N}) = #{máx_viradas}"
