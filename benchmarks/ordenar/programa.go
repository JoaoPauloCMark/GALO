// ordenar: ordena uma lista grande de inteiros
package main

import (
	"fmt"
	"slices"
)

const (
	IM = 139968
	IA = 3877
	IC = 29573
)

func gerar(n int) []int {
	var numeros []int
	semente := 42
	for range n {
		semente = (semente*IA + IC) % IM
		alto := semente
		semente = (semente*IA + IC) % IM
		numeros = append(numeros, alto*IM+semente)
	}
	return numeros
}

func main() {
	n := 400000
	ordenados := gerar(n)
	slices.Sort(ordenados)
	soma := 0
	for i := 0; i < n; i += 1000 {
		soma = (soma + ordenados[i]*(i/1000+1)) % 1000000007
	}
	fmt.Println(ordenados[0], ordenados[n/2], ordenados[n-1], soma)
}
