# spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
def a(i, j)
  1.0 / ((i + j) * (i + j + 1) / 2 + i + 1)
end

def mult_av(v, n)
  Array.new(n) do |i|
    s = 0
    n.times { |j| s += a(i, j) * v[j] }
    s
  end
end

def mult_atv(v, n)
  Array.new(n) do |i|
    s = 0
    n.times { |j| s += a(j, i) * v[j] }
    s
  end
end

def mult_atav(v, n)
  mult_atv(mult_av(v, n), n)
end

N = 150
u = Array.new(N, 1.0)
v = Array.new(N, 0.0)
10.times do
  v = mult_atav(u, N)
  u = mult_atav(v, N)
end
vbv = 0
N.times { |i| vbv += u[i] * v[i] }
vv = 0
N.times { |i| vv += v[i] * v[i] }
puts format("%.9f", Math.sqrt(vbv / vv))
