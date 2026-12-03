// mandelbrot: pontos do conjunto numa grade (decimais em laços apertados)
package main

import "fmt"

func contar(n int) int {
	dentro := 0
	for y := 0; y < n; y++ {
		ci := 2.0*float64(y)/float64(n) - 1.0
		for x := 0; x < n; x++ {
			cr := 2.0*float64(x)/float64(n) - 1.5
			zr := 0.0
			zi := 0.0
			escapou := false
			for range 50 {
				tr := zr*zr - zi*zi + cr
				zi = 2.0*zr*zi + ci
				zr = tr
				if zr*zr+zi*zi > 4.0 {
					escapou = true
					break
				}
			}
			if !escapou {
				dentro++
			}
		}
	}
	return dentro
}

func main() {
	fmt.Println(contar(250))
}
