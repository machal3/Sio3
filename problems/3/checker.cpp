#include "testlib.h"

int main(int argc, char* argv[]) {
    registerTestlibCmd(argc, argv);

    long long n = inf.readLong(3LL, 1000000000000000000LL, "n");

    // Sprawdzamy najpierw odpowiedź wzorcową (jeśli wzorzec byłby błędny -> _fail -> SE)
    long long ax = ans.readLong(1LL, n - 1, "ans_x");
    long long ay = ans.readLong(1LL, n - 1, "ans_y");
    if (ax == ay || ax + ay != n) {
        quitf(_fail, "Plik wzorcowy zawiera niepoprawną parę dla n=%lld", n);
    }

    // Sprawdzamy odpowiedź uczestnika
    long long x = ouf.readLong(1LL, n - 1, "x");
    long long y = ouf.readLong(1LL, n - 1, "y");
    ouf.seekEof();

    if (x == y) {
        quitf(_wa, "Składniki X oraz Y muszą być różne");
    }
    if (x + y != n) {
        quitf(_wa, "Suma X + Y nie jest równa N");
    }

    quitf(_ok, "Poprawny rozkład liczby N na dwa różne składniki");
}
