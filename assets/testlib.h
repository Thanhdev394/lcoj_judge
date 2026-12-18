// testlib.h mini - nhung vao binary qua include_str!, ho tro checker chuan testlib.cpp:
//   #include "testlib.h"
//   int main(int argc, char** argv) {
//       registerTestlibCmd(argc, argv);
//       ... inf / ouf / ans ...
//   }
// Quy uoc exit code:
//   0 (_ok)     = AC
//   1 (_wa)     = WA (loi du lieu ra cua thi sinh)
//   2 (_pe)     = WA / Presentation Error
//   3 (_fail)   = JE (loi bo test inf/ans hoac loi noi bo checker)
//   7 (_points) = diem phan, doc tu dong "points <x>" tren stderr (x thuoc [0, 1])
// Message in ra stderr.
#pragma once

#include <cerrno>
#include <climits>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

enum TResult {
    _ok = 0,
    _wa = 1,
    _pe = 2,
    _fail = 3,
    _dirt = 4,
    _points = 7
};

struct TestlibInStream {
    FILE* f = nullptr;
    const char* name = "stream";
    int fail_code = _wa;

    void open(const char* path, const char* who, int on_fail_code = _wa) {
        f = std::fopen(path, "rb");
        if (f == nullptr) {
            std::fprintf(stderr, "FAIL: cannot open %s file '%s'\n", who, path);
            std::exit(_fail);
        }
        name = who;
        fail_code = on_fail_code;
        // Bo qua UTF-8 BOM (EF BB BF) neu tep duoc luu tu Notepad/Windows.
        unsigned char bom[3] = {0, 0, 0};
        size_t got = std::fread(bom, 1, 3, f);
        if (!(got == 3 && bom[0] == 0xEF && bom[1] == 0xBB && bom[2] == 0xBF)) {
            std::rewind(f);
        }
    }

    [[noreturn]] void fail(const char* fmt, ...) {
        std::fprintf(stderr, "FAIL %s: ", name);
        va_list ap;
        va_start(ap, fmt);
        std::vfprintf(stderr, fmt, ap);
        va_end(ap);
        std::fprintf(stderr, "\n");
        std::exit(fail_code);
    }

    static bool isWs(int c) {
        return c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\v' || c == '\f';
    }

    std::string nextToken() {
        std::string s;
        int c;
        do {
            c = std::fgetc(f);
        } while (c != EOF && isWs(c));
        if (c == EOF) fail("unexpected end of file, expected token");
        while (c != EOF && !isWs(c)) {
            s.push_back(static_cast<char>(c));
            c = std::fgetc(f);
        }
        if (c != EOF) std::ungetc(c, f);
        return s;
    }

    std::string readToken() { return nextToken(); }
    std::string readWord() { return nextToken(); }

    std::string readLine() {
        std::string s;
        int c = std::fgetc(f);
        if (c == EOF) fail("unexpected end of file, expected line");
        while (c != EOF && c != '\n') {
            if (c != '\r') s.push_back(static_cast<char>(c));
            c = std::fgetc(f);
        }
        return s;
    }

    std::string readString() { return readLine(); }

    char readChar() {
        int c = std::fgetc(f);
        if (c == EOF) fail("unexpected end of file, expected char");
        return static_cast<char>(c);
    }

    void readSpace() {
        int c = std::fgetc(f);
        if (c != ' ') fail("expected space");
    }

    bool seekEoln() {
        int c;
        do {
            c = std::fgetc(f);
        } while (c == ' ' || c == '\t' || c == '\r');
        if (c == EOF || c == '\n') {
            if (c == '\n') std::ungetc(c, f);
            return true;
        }
        std::ungetc(c, f);
        return false;
    }

    void readEoln() {
        int c = std::fgetc(f);
        if (c == '\r') c = std::fgetc(f);
        if (c != '\n' && c != EOF) fail("expected end of line");
    }

    bool eof() {
        int c = std::fgetc(f);
        if (c == EOF) return true;
        std::ungetc(c, f);
        return false;
    }

    bool seekEof() {
        int c;
        do {
            c = std::fgetc(f);
        } while (c != EOF && isWs(c));
        if (c == EOF) return true;
        std::ungetc(c, f);
        return false;
    }

    void readEof() {
        if (!seekEof()) {
            std::string extra = nextToken();
            fail("extra token at end of file: '%s'", extra.c_str());
        }
    }

    long long readLong() {
        std::string t = nextToken();
        if (t.empty()) fail("expected long long, got empty token");
        // Chan khoang trang dau (strtoll bo qua) hoac ky tu rac.
        if (isWs(static_cast<unsigned char>(t[0])))
            fail("expected long long, got '%s'", t.c_str());
        errno = 0;
        char* end = nullptr;
        long long v = std::strtoll(t.c_str(), &end, 10);
        if (errno == ERANGE || end == nullptr || end == t.c_str() || *end != '\0')
            fail("expected valid 64-bit integer, got '%s'", t.c_str());
        return v;
    }

    long long readLong(long long minv, long long maxv) {
        long long v = readLong();
        if (v < minv || v > maxv)
            fail("integer %lld out of range [%lld, %lld]", v, minv, maxv);
        return v;
    }

    int readInt() {
        long long v = readLong();
        if (v < INT_MIN || v > INT_MAX)
            fail("32-bit integer out of range: %lld", v);
        return static_cast<int>(v);
    }

    int readInt(int minv, int maxv) {
        int v = readInt();
        if (v < minv || v > maxv)
            fail("integer %d out of range [%d, %d]", v, minv, maxv);
        return v;
    }

    double readDouble() {
        std::string t = nextToken();
        if (t.empty()) fail("expected double, got empty token");
        errno = 0;
        char* end = nullptr;
        double v = std::strtod(t.c_str(), &end);
        // Tu choi NaN, Inf va tran so (cho phep underflow ve 0.0 nhu 1e-400).
        if (end == nullptr || end == t.c_str() || *end != '\0' || !std::isfinite(v) || (errno == ERANGE && v != 0.0))
            fail("expected finite double, got '%s'", t.c_str());
        return v;
    }

    double readDouble(double minv, double maxv) {
        double v = readDouble();
        if (v < minv || v > maxv)
            fail("double %.12g out of range [%.12g, %.12g]", v, minv, maxv);
        return v;
    }
};

static TestlibInStream inf;
static TestlibInStream ouf;
static TestlibInStream ans;
static int __testlib_start_position = 4;

// So sanh so thuc chuan Codeforces/ICPC: sai so tuyet doi hoac tuong doi theo gia tri ky vong.
inline bool doubleCompare(double expected, double result, double MAX_DOUBLE_ERROR) {
    if (std::isnan(expected)) return std::isnan(result);
    if (std::isinf(expected)) return std::isinf(result) && ((expected > 0) == (result > 0));
    if (std::isnan(result) || std::isinf(result)) return false;
    if (!std::isfinite(MAX_DOUBLE_ERROR) || MAX_DOUBLE_ERROR < 0.0) return false;
    double diff = std::fabs(expected - result);
    if (diff <= MAX_DOUBLE_ERROR + 1e-15) return true;
    double denom = std::fabs(expected);
    if (denom < 1.0) denom = 1.0;
    return diff <= MAX_DOUBLE_ERROR * denom + 1e-15;
}

// Diem phan: exit code 7 + dong "points <x>" tren stderr.
[[noreturn]] inline void quitp(double p) {
    if (!std::isfinite(p)) {
        std::fprintf(stderr, "FAIL: non-finite points\n");
        std::exit(_fail);
    }
    std::fprintf(stderr, "points %.10g\n", p);
    std::exit(_points);
}

[[noreturn]] inline void quitp(double p, const char* fmt, ...) {
    if (!std::isfinite(p)) {
        std::fprintf(stderr, "FAIL: non-finite points\n");
        std::exit(_fail);
    }
    std::fprintf(stderr, "points %.10g ", p);
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fprintf(stderr, "\n");
    std::exit(_points);
}

[[noreturn]] inline void quitf(int code, const char* fmt, ...) {
    std::fprintf(stderr, "%s: ", code == _ok ? "OK" : "FAIL");
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fprintf(stderr, "\n");
    std::exit(code);
}

[[noreturn]] inline void quit(int code, const std::string& msg) {
    quitf(code, "%s", msg.c_str());
}

inline void ensure(bool cond) {
    if (cond) return;
    std::fprintf(stderr, "FAIL: condition failed\n");
    std::exit(_wa);
}

inline void ensuref(bool cond, const char* fmt, ...) {
    if (cond) return;
    std::fprintf(stderr, "FAIL: ");
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fprintf(stderr, "\n");
    std::exit(_wa);
}

inline void registerTestlibCmd(int argc, char** argv) {
    std::setvbuf(stderr, nullptr, _IONBF, 0);
    if (argc < 4 + __testlib_start_position - 4) {
        std::fprintf(stderr, "FAIL: registerTestlibCmd: argc < 4\n");
        std::exit(_fail);
    }
    // Loi doc input/answer la loi he thong/bo test (_fail = JE), khong phai WA cua thi sinh.
    inf.open(argv[1], "input", _fail);
    ouf.open(argv[2], "output", _wa);
    ans.open(argv[3], "answer", _fail);
}
