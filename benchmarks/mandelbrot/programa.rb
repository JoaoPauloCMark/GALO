# mandelbrot: pontos do conjunto numa grade (decimais em laços apertados)
def contar(n)
  dentro = 0
  n.times do |y|
    ci = 2.0 * y / n - 1.0
    n.times do |x|
      cr = 2.0 * x / n - 1.5
      zr = 0.0
      zi = 0.0
      escapou = false
      50.times do
        tr = zr * zr - zi * zi + cr
        zi = 2.0 * zr * zi + ci
        zr = tr
        if zr * zr + zi * zi > 4.0
          escapou = true
          break
        end
      end
      dentro += 1 unless escapou
    end
  end
  dentro
end

puts contar(250)
