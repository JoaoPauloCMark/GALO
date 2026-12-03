// json: gera, escreve e lê de volta um documento JSON
package main

import (
	"encoding/json"
	"fmt"
	"strconv"
)

type Item struct {
	ID    int      `json:"id"`
	Nome  string   `json:"nome"`
	Preco float64  `json:"preco"`
	Tags  []string `json:"tags"`
	Ativo bool     `json:"ativo"`
}

type Documento struct {
	Itens []Item `json:"itens"`
	Total int    `json:"total"`
}

func montar(n int) Documento {
	var itens []Item
	for i := range n {
		itens = append(itens, Item{
			ID:    i,
			Nome:  "item " + strconv.Itoa(i),
			Preco: float64(i)*1.5 + 0.25,
			Tags:  []string{"a", "b", strconv.Itoa(i % 7)},
			Ativo: i%3 == 0,
		})
	}
	return Documento{Itens: itens, Total: n}
}

func somar(dados Documento) {
	somaIDs := 0
	ativos := 0
	somaPrecos := 0.0
	letras := 0
	for _, item := range dados.Itens {
		somaIDs += item.ID
		if item.Ativo {
			ativos++
		}
		somaPrecos += item.Preco
		letras += len(item.Nome) + len(item.Tags)
	}
	fmt.Println(somaIDs, ativos, fmt.Sprintf("%.2f", somaPrecos), letras, dados.Total)
}

func main() {
	texto, err := json.Marshal(montar(20000))
	if err != nil {
		panic(err)
	}
	var dados Documento
	if err := json.Unmarshal(texto, &dados); err != nil {
		panic(err)
	}
	somar(dados)
}
