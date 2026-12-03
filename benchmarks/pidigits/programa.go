// pidigits: dígitos de pi pelo algoritmo de torneira (inteiros sem limite de tamanho)
package main

import (
	"fmt"
	"math/big"
)

func piDigitos(total int) {
	i, k, linha := 0, int64(0), int64(0)
	k1 := int64(1)
	n, a, d := big.NewInt(1), big.NewInt(0), big.NewInt(1)
	t, u := new(big.Int), new(big.Int)
	soma := new(big.Int)
	aux := new(big.Int)
	for {
		k++
		t.Mul(n, aux.SetInt64(2))
		n.Mul(n, aux.SetInt64(k))
		a.Add(a, t)
		k1 += 2
		a.Mul(a, aux.SetInt64(k1))
		d.Mul(d, aux.SetInt64(k1))
		if a.Cmp(n) >= 0 {
			// t = (n * 3 + a) // d
			soma.Mul(n, aux.SetInt64(3))
			soma.Add(soma, a)
			t.Quo(soma, d)
			// u = (n * 3 + a) % d + n
			soma.Mul(n, aux.SetInt64(3))
			soma.Add(soma, a)
			u.Rem(soma, d)
			u.Add(u, n)
			if d.Cmp(u) > 0 {
				linha = linha*10 + t.Int64()
				i++
				if i%10 == 0 {
					fmt.Printf("%010d\t:%d\n", linha, i)
					linha = 0
				}
				if i >= total {
					return
				}
				a.Sub(a, aux.Mul(d, t))
				a.Mul(a, aux.SetInt64(10))
				n.Mul(n, aux.SetInt64(10))
			}
		}
	}
}

func main() {
	piDigitos(1000)
}
