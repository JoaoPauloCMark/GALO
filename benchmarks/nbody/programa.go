// n-body: simulação de 5 planetas (decimais e campos de estruturas)
package main

import (
	"fmt"
	"math"
)

// variáveis float64 (e não constantes sem tipo) para que cada operação seja
// arredondada como na referência, em vez de calculada com precisão exata
var (
	pi         = 3.141592653589793
	massaSolar = 4 * pi * pi
	diasPorAno = 365.24
)

type Corpo struct {
	x, y, z, vx, vy, vz, massa float64
}

func corpos() []Corpo {
	return []Corpo{
		{0.0, 0.0, 0.0, 0.0, 0.0, 0.0, massaSolar},
		{4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
			1.66007664274403694e-03 * diasPorAno, 7.69901118419740425e-03 * diasPorAno,
			-6.90460016972063023e-05 * diasPorAno, 9.54791938424326609e-04 * massaSolar},
		{8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
			-2.76742510726862411e-03 * diasPorAno, 4.99852801234917238e-03 * diasPorAno,
			2.30417297573763929e-05 * diasPorAno, 2.85885980666130812e-04 * massaSolar},
		{1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
			2.96460137564761618e-03 * diasPorAno, 2.37847173959480950e-03 * diasPorAno,
			-2.96589568540237556e-05 * diasPorAno, 4.36624404335156298e-05 * massaSolar},
		{1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
			2.68067772490389322e-03 * diasPorAno, 1.62824170038242295e-03 * diasPorAno,
			-9.51592254519715870e-05 * diasPorAno, 5.15138902046611451e-05 * massaSolar},
	}
}

func ajustarMomento(cs []Corpo) {
	px, py, pz := 0.0, 0.0, 0.0
	for i := range cs {
		c := &cs[i]
		px += c.vx * c.massa
		py += c.vy * c.massa
		pz += c.vz * c.massa
	}
	cs[0].vx = -px / massaSolar
	cs[0].vy = -py / massaSolar
	cs[0].vz = -pz / massaSolar
}

func energia(cs []Corpo) float64 {
	e := 0.0
	n := len(cs)
	for i := 0; i < n; i++ {
		a := &cs[i]
		e += 0.5 * a.massa * (a.vx*a.vx + a.vy*a.vy + a.vz*a.vz)
		for j := i + 1; j < n; j++ {
			b := &cs[j]
			dx, dy, dz := a.x-b.x, a.y-b.y, a.z-b.z
			e -= a.massa * b.massa / math.Sqrt(dx*dx+dy*dy+dz*dz)
		}
	}
	return e
}

func avancar(cs []Corpo, dt float64) {
	n := len(cs)
	for i := 0; i < n; i++ {
		a := &cs[i]
		for j := i + 1; j < n; j++ {
			b := &cs[j]
			dx, dy, dz := a.x-b.x, a.y-b.y, a.z-b.z
			d2 := dx*dx + dy*dy + dz*dz
			mag := dt / (d2 * math.Sqrt(d2))
			a.vx -= dx * b.massa * mag
			a.vy -= dy * b.massa * mag
			a.vz -= dz * b.massa * mag
			b.vx += dx * a.massa * mag
			b.vy += dy * a.massa * mag
			b.vz += dz * a.massa * mag
		}
	}
	for i := range cs {
		c := &cs[i]
		c.x += dt * c.vx
		c.y += dt * c.vy
		c.z += dt * c.vz
	}
}

func main() {
	const N = 50000
	cs := corpos()
	ajustarMomento(cs)
	fmt.Printf("%.9f\n", energia(cs))
	for range N {
		avancar(cs, 0.01)
	}
	fmt.Printf("%.9f\n", energia(cs))
}
