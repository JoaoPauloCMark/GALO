// crivo de Eratóstenes: quantos primos até N (fatia de booleanos)
package main

import "fmt"

func crivo(n int) int {
	primo := make([]bool, n+1)
	for i := range primo {
		primo[i] = true
	}
	quantos := 0
	for i := 2; i <= n; i++ {
		if primo[i] {
			quantos++
			for k := i * i; k <= n; k += i {
				primo[k] = false
			}
		}
	}
	return quantos
}

func main() {
	fmt.Println(crivo(2000000))
}
