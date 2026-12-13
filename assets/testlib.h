// testlib.h mini - nhung vao binary qua include_str!, ho tro checker lech testlib.cpp:
//   #include "testlib.h"
//   int main(int argc, char** argv) {
//       registerTestlibCmd(argc, argv);
//       ... inf / ouf / ans ...
//   }
// Quy uong exit code: 0 = AC, 1/2 = WA, 7 = lay diem tu stderr (dau "points <x>"),
// khac = JE. Message in ra stderr.
#pragma once

#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

struct TestlibInStream {
    FILE* f = nullptr;
    const char* name = "stream";

    void open(const char* path, const char* who) {
        f = std::fopen(path, "rb");
        if (f == nullptr) {
            std::fprintf(stderr, "FAIL: cannot open %s file '%s'\n", who, path);
            std::exit(3);
        }
        name = who;
    }

    [[noreturn]] void fail(const char* fmt, ...) {
        std::fprintf(stderr, "FAIL %s: ", name);
        va_list ap;
        va_start(ap, fmt);
        std::vfprintf(stderr, fmt, ap);
        va_end(ap);
        std::fprintf(stderr, "\n");
        std::exit(1);
    }

    std::string nextToken() {
        std::string s;
        int c;
        do {
            c = std::fgetc(f);
        } while (c != EOF && (c == ' ' || c == '\t' || c == '\r' || c == '\n'));
        if (c == EOF) fail("unexpected end of file, expected token");
        while (c != EOF && c != ' ' && c != '\t' && c != '\r' && c != '\n') {
            s.push_back(static_cast<char>(c));
            c = std::fgetc(f);
        }
        return s;
    }

    bool seekEof() {
        int c;
        do {
            c = std::fgetc(f);
        } while (c == ' ' || c == '\t' || c == '\r' || c == '\n');
        if (c == EOF) return true;
        std::ungetc(c, f);
        return false;
    }

    long long readLong() {
        std::string t = nextToken();
        char* end = nullptr;
        long long v = std::strtoll(t.c_str(), &end, 10);
        if (end == nullptr || *end != '\0')
            fail("expected long long, got '%s'", t.c_str());
        return v;
    }

    int readInt() {
        long long v = readLong();
        if (v < -2147483648LL || v > 2147483647LL)
            fail("integer out of range: %lld", v);
        return static_cast<int>(v);
    }

    double readDouble() {
        std::string t = nextToken();
        char* end = nullptr;
        double v = std::strtod(t.c_str(), &end);
        if (end == nullptr || *end != '\0')
            fail("expected double, got '%s'", t.c_str());
        return v;
    }
};

static TestlibInStream inf;
static TestlibInStream ouf;
static TestlibInStream ans;
static int __testlib_start_position = 4;

// Diem phan: exit code 7 + dong "points <x>" tren stderr.
[[noreturn]] inline void quitp(double p) {
    std::fprintf(stderr, "points %.10g\n", p);
    std::exit(7);
}

[[noreturn]] inline void quitf(int code, const char* fmt, ...) {
    std::fprintf(stderr, "FAIL: ");
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fprintf(stderr, "\n");
    std::exit(code);
}

inline void ensuref(bool cond, const char* fmt, ...) {
    if (cond) return;
    std::fprintf(stderr, "FAIL: ");
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fprintf(stderr, "\n");
    std::exit(1);
}

inline void registerTestlibCmd(int argc, char** argv) {
    std::setvbuf(stderr, nullptr, _IONBF, 0);
    if (argc < 4 + __testlib_start_position - 4) {
        std::fprintf(stderr, "FAIL: registerTestlibCmd: argc < 4\n");
        std::exit(3);
    }
    inf.open(argv[1], "input");
    ouf.open(argv[2], "output");
    ans.open(argv[3], "answer");
}
