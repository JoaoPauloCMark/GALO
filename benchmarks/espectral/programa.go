// spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
package main

import (
	"fmt"
	"math"
)

func a(i, j int) float64 {
	return 1.0 / float64((i+j)*(i+j+1)/2+i+1)
}

func multAv(v []float64, n int) []float64 {
	r := make([]float64, n)
	for i := 0; i < n; i++ {
		s := 0.0
		for j := 0; j < n; j++ {
			s += a(i, j) * v[j]
		}
		r[i] = s
	}
	return r
}

func multAtv(v []float64, n int) []float64 {
	r := make([]float64, n)
	for i := 0; i < n; i++ {
		s := 0.0
		for j := 0; j < n; j++ {
			s += a(j, i) * v[j]
		}
		r[i] = s
	}
	return r
}

func multAtav(v []float64, n int) []float64 {
	return multAtv(multAv(v, n), n)
}

func main() {
	const N = 150
	u := make([]float64, N)
	for i := range u {
		u[i] = 1.0
	}
	v := make([]float64, N)
	for range 10 {
		v = multAtav(u, N)
		u = multAtav(v, N)
	}
	vbv := 0.0
	vv := 0.0
	for i := 0; i < N; i++ {
		vbv += u[i] * v[i]
	}
	for i := 0; i < N; i++ {
		vv += v[i] * v[i]
	}
	fmt.Printf("%.9f\n", math.Sqrt(vbv/vv))
}
