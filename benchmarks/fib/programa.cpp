// fib: Fibonacci recursivo (custo de chamadas de função)
#include <iostream>

static int fib(int n) {
    if (n < 2)
        return n;
    return fib(n - 1) + fib(n - 2);
}

int main() {
    std::cout << fib(30) << '\n';
    return 0;
}
