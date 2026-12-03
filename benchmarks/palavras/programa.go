// palavras: conta palavras de um texto (dividir texto e mapa de contagem)
package main

import (
	"cmp"
	"fmt"
	"slices"
	"strconv"
	"strings"
)

const (
	IM = 139968
	IA = 3877
	IC = 29573
)

func gerarTexto(n int) string {
	var partes []string
	semente := 42
	for range n {
		semente = (semente*IA + IC) % IM
		partes = append(partes, "p"+strconv.Itoa(semente%2000))
	}
	return strings.Join(partes, " ")
}

func contarPalavras(texto string) map[string]int {
	contagem := map[string]int{}
	for _, palavra := range strings.Split(texto, " ") {
		contagem[palavra]++
	}
	return contagem
}

func main() {
	contagem := contarPalavras(gerarTexto(300000))
	ordem := make([]string, 0, len(contagem))
	for p := range contagem {
		ordem = append(ordem, p)
	}
	slices.SortFunc(ordem, func(a, b string) int {
		if c := cmp.Compare(contagem[b], contagem[a]); c != 0 {
			return c
		}
		return strings.Compare(a, b)
	})
	for _, palavra := range ordem[:5] {
		fmt.Println(palavra, contagem[palavra])
	}
	fmt.Println(len(contagem))
}
