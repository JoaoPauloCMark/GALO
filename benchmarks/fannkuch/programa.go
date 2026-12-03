// fannkuch-redux: permutações e inversões de prefixos (fatias e laços)
package main

import "fmt"

func fannkuch(n int) (int, int) {
	perm1 := make([]int, n)
	for i := range perm1 {
		perm1[i] = i
	}
	perm := make([]int, n)
	contagem := make([]int, n)
	maxViradas := 0
	soma := 0
	numPerm := 0
	r := n
	for {
		for r != 1 {
			contagem[r-1] = r
			r--
		}
		for i := 0; i < n; i++ {
			perm[i] = perm1[i]
		}
		viradas := 0
		k := perm[0]
		for k != 0 {
			i, j := 0, k
			for i < j {
				perm[i], perm[j] = perm[j], perm[i]
				i++
				j--
			}
			viradas++
			k = perm[0]
		}
		if viradas > maxViradas {
			maxViradas = viradas
		}
		if numPerm%2 == 0 {
			soma += viradas
		} else {
			soma -= viradas
		}
		for {
			if r == n {
				return soma, maxViradas
			}
			primeiro := perm1[0]
			for i := 0; i < r; i++ {
				perm1[i] = perm1[i+1]
			}
			perm1[r] = primeiro
			contagem[r]--
			if contagem[r] > 0 {
				break
			}
			r++
		}
		numPerm++
	}
}

func main() {
	const N = 9
	soma, maxViradas := fannkuch(N)
	fmt.Println(soma)
	fmt.Printf("Pfannkuchen(%d) = %d\n", N, maxViradas)
}
