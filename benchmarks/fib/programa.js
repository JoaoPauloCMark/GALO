// fib: Fibonacci recursivo ingênuo (chamadas de função e aritmética de inteiros)
function fib(n) {
  if (n < 2) {
    return n;
  }
  return fib(n - 1) + fib(n - 2);
}

console.log(fib(30));
