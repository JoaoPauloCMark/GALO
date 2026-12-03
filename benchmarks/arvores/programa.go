// binary-trees: cria e percorre muitas árvores binárias (alocação e recursão)
package main

import "fmt"

type No struct {
	esq, dir *No
}

func criar(p int) *No {
	if p == 0 {
		return &No{}
	}
	return &No{criar(p - 1), criar(p - 1)}
}

func conferir(a *No) int {
	if a.esq == nil {
		return 1
	}
	return 1 + conferir(a.esq) + conferir(a.dir)
}

func main() {
	n := 14
	minima := 4
	maxima := max(minima+2, n)
	fmt.Printf("esticada de profundidade %d: %d\n", maxima+1, conferir(criar(maxima+1)))
	longa := criar(maxima)
	for p := minima; p <= maxima; p += 2 {
		vezes := 1 << (maxima - p + minima)
		total := 0
		for range vezes {
			total += conferir(criar(p))
		}
		fmt.Printf("%d árvores de profundidade %d: %d\n", vezes, p, total)
	}
	fmt.Printf("longa de profundidade %d: %d\n", maxima, conferir(longa))
}
