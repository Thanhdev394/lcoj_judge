// Code chuan dung cho Auto Test-Gen: tong day so.
// Doc n, roi doc n so nguyen, in ra tong chung.
#include <cstdio>

int main() {
    long long n;
    if (scanf("%lld", &n) != 1) return 0;
    long long s = 0, x;
    for (long long i = 0; i < n; i++) {
        if (scanf("%lld", &x) != 1) return 0;
        s += x;
    }
    printf("%lld\n", s);
    return 0;
}
