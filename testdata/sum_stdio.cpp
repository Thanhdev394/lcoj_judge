// Bai nop dung stdio (stdin/stdout) - kiem tra io_mode=auto chon stdio.
#include <cstdio>

int main() {
    long long n;
    if (scanf("%lld", &n) != 1) return 1;
    long long s = 0, x;
    for (long long i = 0; i < n; i++) {
        if (scanf("%lld", &x) != 1) return 1;
        s += x;
    }
    printf("%lld\n", s);
    return 0;
}
