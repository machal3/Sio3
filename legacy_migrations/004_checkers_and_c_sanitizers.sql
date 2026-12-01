-- Etap 4 (v0.4): Sprawdzaczki własne (`testlib.h`) oraz zadania C z `-fsanitize=address,undefined` i testami jednostkowymi

ALTER TABLE problems
    ADD COLUMN eval_mode TEXT NOT NULL DEFAULT 'cpp_io'
        CHECK (eval_mode IN ('cpp_io', 'c_unit')),
    ADD COLUMN checker_path TEXT,
    ADD COLUMN harness_path TEXT,
    ADD COLUMN starter_code TEXT NOT NULL DEFAULT '';

ALTER TABLE submission_test_results
    ADD COLUMN diagnostic TEXT;

-- Szablony startowe dla zadań 1 i 2
UPDATE problems
SET starter_code = '#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    long long a, b;
    if (std::cin >> a >> b) {
        std::cout << (a + b) << ''\n'';
    }
    return 0;
}
'
WHERE id = 1;

UPDATE problems
SET starter_code = '#include <algorithm>
#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    int n;
    if (!(std::cin >> n)) return 0;

    long long current = 0, best = -4000000000000000000LL;
    for (int i = 0; i < n; ++i) {
        long long x;
        std::cin >> x;
        current = std::max(x, current + x);
        best = std::max(best, current);
    }
    std::cout << best << ''\n'';
    return 0;
}
'
WHERE id = 2;

-- Zadanie #3: C++20 oceniane własną sprawdzaczką `testlib.h`
INSERT INTO problems (
    id, slug, title, statement, time_limit_ms, memory_limit_kb, eval_mode, checker_path, starter_code
)
VALUES (
    3,
    'rozklad-sumy-testlib',
    'Rozkład na dwa różne składniki (testlib.h)',
    'Dana jest liczba całkowita N (3 <= N <= 10^18). Wypisz dowolne dwie RÓŻNE dodatnie liczby całkowite X oraz Y (X >= 1, Y >= 1, X != Y), takie że X + Y = N. Zadanie ma wiele poprawnych rozwiązań — poprawność pary weryfikuje własna sprawdzaczka oparta o testlib.h.',
    1000,
    262144,
    'cpp_io',
    '3/checker.cpp',
    '#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    long long n;
    if (std::cin >> n) {
        std::cout << 1 << '' '' << (n - 1) << ''\n'';
    }
    return 0;
}
'
)
ON CONFLICT (id) DO NOTHING;

INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample)
VALUES
    (3, 1, '1 (przykład N=10)', '3/1.in', '3/1.out', TRUE),
    (3, 2, '2 (najmniejsze N=3)', '3/2.in', '3/2.out', FALSE),
    (3, 3, '3 (parzyste N=100 — pułapka X=Y)', '3/3.in', '3/3.out', FALSE),
    (3, 4, '4 (duże N=10^18)', '3/4.in', '3/4.out', FALSE)
ON CONFLICT (problem_id, ordinal) DO NOTHING;

-- Zadanie #4: Język C kompilowany z `-fsanitize=address,undefined` i linkowany z testami jednostkowymi
INSERT INTO problems (
    id, slug, title, statement, time_limit_ms, memory_limit_kb, eval_mode, harness_path, starter_code
)
VALUES (
    4,
    'c-filtr-dodatnich-asan',
    'Filtrowanie tablicy w C (ASan + UBSan + testy jednostkowe)',
    'Zaimplementuj w języku C (bez funkcji main!) funkcję:

int *copy_positive(const int *src, size_t n, size_t *out_len);

Funkcja powinna policzyć elementy ściśle dodatnie (> 0) w tablicy src[0..n-1], zapisać ich liczbę pod *out_len, a następnie:
- jeśli brak elementów dodatnich (lub n == 0): zwrócić NULL,
- w przeciwnym razie: zaalokować przez malloc dokładnie (*out_len * sizeof(int)) bajtów, skopiować dodatnie elementy z zachowaniem kolejności i zwrócić wskaźnik.

Twój kod jest kompilowany z flagami: gcc -O1 -g -std=c17 -fsanitize=address,undefined i linkowany z zestawem testów jednostkowych.',
    1000,
    262144,
    'c_unit',
    '4/harness.c',
    '#include <stddef.h>
#include <stdlib.h>

int *copy_positive(const int *src, size_t n, size_t *out_len) {
    size_t count = 0;
    for (size_t i = 0; i < n; ++i) {
        if (src[i] > 0) {
            ++count;
        }
    }
    *out_len = count;
    if (count == 0) {
        return NULL;
    }

    int *res = (int *)malloc(count * sizeof(int));
    if (!res) {
        return NULL;
    }

    size_t pos = 0;
    for (size_t i = 0; i < n; ++i) {
        if (src[i] > 0) {
            res[pos++] = src[i];
        }
    }
    return res;
}
'
)
ON CONFLICT (id) DO NOTHING;

INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample)
VALUES
    (4, 1, '1 (tablica mieszana)', '4/1.in', '4/1.out', TRUE),
    (4, 2, '2 (pusta tablica i brak dodatnich)', '4/2.in', '4/2.out', FALSE),
    (4, 3, '3 (dokładne granice bufora — ASan)', '4/3.in', '4/3.out', FALSE),
    (4, 4, '4 (INT_MIN / INT_MAX — UBSan)', '4/4.in', '4/4.out', FALSE)
ON CONFLICT (problem_id, ordinal) DO NOTHING;

SELECT setval(
    pg_get_serial_sequence('problems', 'id'),
    COALESCE((SELECT MAX(id) FROM problems), 1)
);
