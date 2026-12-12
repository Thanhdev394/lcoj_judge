// Bai nop dung freopen (SUM.INP/SUM.OUT) - kiem tra io_mode=auto phat hien file IO.
#include <cstdio>

int main() {
    if (!freopen("SUM.INP", "r", stdin)) return 1;
    if (!freopen("SUM.OUT", "w", stdout)) return 1;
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
