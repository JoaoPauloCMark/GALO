// k-nucleotide: frequência de trechos de DNA (mapas com chaves de texto)
package main

import (
	"cmp"
	"fmt"
	"slices"
	"strings"
)

const (
	IM = 139968
	IA = 3877
	IC = 29573
)

func gerarDNA(n int) string {
	const letras = "ACGT"
	var b strings.Builder
	b.Grow(n)
	semente := 42
	for range n {
		semente = (semente*IA + IC) % IM
		b.WriteByte(letras[semente*4/IM])
	}
	return b.String()
}

func frequencias(dna string, k int) map[string]int {
	contagem := map[string]int{}
	for i := 0; i < len(dna)-k+1; i++ {
		contagem[dna[i:i+k]]++
	}
	return contagem
}

func main() {
	dna := gerarDNA(200000)
	for _, k := range []int{1, 2} {
		contagem := frequencias(dna, k)
		total := len(dna) - k + 1
		trechos := make([]string, 0, len(contagem))
		for t := range contagem {
			trechos = append(trechos, t)
		}
		slices.SortFunc(trechos, func(a, b string) int {
			if c := cmp.Compare(contagem[b], contagem[a]); c != 0 {
				return c
			}
			return strings.Compare(a, b)
		})
		for _, trecho := range trechos {
			fmt.Println(trecho, contagem[trecho]*100000/total)
		}
	}
	for _, trecho := range []string{"GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"} {
		fmt.Printf("%d\t%s\n", frequencias(dna, len(trecho))[trecho], trecho)
	}
}
