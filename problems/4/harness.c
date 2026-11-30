#include <limits.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Deklaracja funkcji implementowanej przez studenta w pliku solution.c */
int *copy_positive(const int *src, size_t n, size_t *out_len);

static int check_suite_1_mixed(void) {
    const int in[] = {-5, 3, 0, 12, -1, 7};
    const int exp[] = {3, 12, 7};
    size_t len = 999;
    int *res = copy_positive(in, 6, &len);
    if (len != 3 || res == NULL) {
        printf("FAIL: oczekiwano dlugosci 3 i niepustego wskaznika (len=%zu)\n", len);
        free(res);
        return 0;
    }
    for (size_t i = 0; i < 3; ++i) {
        if (res[i] != exp[i]) {
            printf("FAIL: bledny element na indeksie %zu (jest %d, oczekiwano %d)\n", i, res[i], exp[i]);
            free(res);
            return 0;
        }
    }
    free(res);
    return 1;
}

static int check_suite_2_empty_and_nonpositive(void) {
    const int nonpos[] = {0, -10, -1, 0};
    size_t len = 123;
    int *res1 = copy_positive(nonpos, 4, &len);
    if (len != 0 || res1 != NULL) {
        printf("FAIL: dla braku liczb dodatnich oczekiwano *out_len == 0 oraz NULL\n");
        free(res1);
        return 0;
    }

    len = 456;
    int *res2 = copy_positive(NULL, 0, &len);
    if (len != 0 || res2 != NULL) {
        printf("FAIL: dla n == 0 oczekiwano *out_len == 0 oraz NULL\n");
        free(res2);
        return 0;
    }
    return 1;
}

static int check_suite_3_exact_bounds_asan(void) {
    /* Tablica na stercie o dokladnym rozmiarze — odczyt src[n] wywola natychmiast blad ASan! */
    size_t n = 17;
    int *src = (int *)malloc(n * sizeof(int));
    if (!src) return 0;
    for (size_t i = 0; i < n; ++i) {
        src[i] = (i % 2 == 0) ? (int)(i + 1) : -(int)(i + 1);
    }

    size_t out_len = 0;
    int *res = copy_positive(src, n, &out_len);
    free(src);

    if (out_len != 9 || res == NULL) {
        printf("FAIL: oczekiwano out_len == 9 (otrzymano %zu)\n", out_len);
        free(res);
        return 0;
    }
    for (size_t i = 0; i < 9; ++i) {
        int expected = (int)(2 * i + 1);
        if (res[i] != expected) {
            printf("FAIL: bledna wartosc pod indeksem %zu\n", i);
            free(res);
            return 0;
        }
    }
    free(res);
    return 1;
}

static int check_suite_4_extreme_int_ubsan(void) {
    /* Zawiera INT_MIN oraz INT_MAX — np. obliczenie `-src[i]` dla INT_MIN wywola blad UBSan! */
    const int in[] = {INT_MIN, -1, 0, 1, INT_MAX};
    size_t len = 0;
    int *res = copy_positive(in, 5, &len);
    if (len != 2 || res == NULL) {
        printf("FAIL: oczekiwano 2 elementow dodatnich\n");
        free(res);
        return 0;
    }
    if (res[0] != 1 || res[1] != INT_MAX) {
        printf("FAIL: niepoprawne wartosci dla skrajnych int\n");
        free(res);
        return 0;
    }
    free(res);
    return 1;
}

int main(void) {
    char suite[64];
    if (scanf("%63s", suite) != 1) {
        printf("FAIL: brak nazwy zestawu testowego\n");
        return 0;
    }

    int ok = 0;
    if (strcmp(suite, "SUITE_1_MIXED") == 0) {
        ok = check_suite_1_mixed();
    } else if (strcmp(suite, "SUITE_2_EMPTY_AND_NONPOS") == 0) {
        ok = check_suite_2_empty_and_nonpositive();
    } else if (strcmp(suite, "SUITE_3_EXACT_BOUNDS_ASAN") == 0) {
        ok = check_suite_3_exact_bounds_asan();
    } else if (strcmp(suite, "SUITE_4_EXTREME_INT_UBSAN") == 0) {
        ok = check_suite_4_extreme_int_ubsan();
    } else {
        printf("FAIL: nieznany zestaw %s\n", suite);
        return 0;
    }

    if (ok) {
        printf("PASS\n");
    }
    return 0;
}
