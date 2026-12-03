// regex: busca e troca com expressões regulares num texto de DNA
package main

import (
	"fmt"
	"regexp"
	"strings"
)

const (
	IM = 139968
	IA = 3877
	IC = 29573
)

func gerarDNA(n int) string {
	const letras = "acgt"
	var b strings.Builder
	b.Grow(n)
	semente := 42
	for range n {
		semente = (semente*IA + IC) % IM
		b.WriteByte(letras[semente*4/IM])
	}
	return b.String()
}

func main() {
	dna := gerarDNA(300000)
	variantes := []string{
		"agggtaaa|tttaccct", "[cgt]gggtaaa|tttaccc[acg]", "a[act]ggtaaa|tttacc[agt]t",
		"ag[act]gtaaa|tttac[agt]ct", "agg[act]taaa|ttta[agt]cct", "aggg[acg]aaa|ttt[cgt]ccct",
		"agggt[cgt]aa|tt[acg]accct", "agggta[cgt]a|t[acg]taccct", "agggtaa[cgt]|[acg]ttaccct",
	}
	for _, v := range variantes {
		fmt.Println(v, len(regexp.MustCompile(v).FindAllString(dna, -1)))
	}
	trocas := [][2]string{{"a[cg]t", "<1>"}, {"g[at]c", "<22>"}, {"tt+a", "-"}, {"c(g|t)g", "${1}"}}
	for _, tr := range trocas {
		dna = regexp.MustCompile(tr[0]).ReplaceAllString(dna, tr[1])
	}
	fmt.Println(len(dna))
}
