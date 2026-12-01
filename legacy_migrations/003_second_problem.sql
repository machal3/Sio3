-- Etap 3 (v0.3): Drugie zadanie algorytmiczne na listę zadań (algorytm Kadane)

INSERT INTO problems (id, slug, title, statement, time_limit_ms, memory_limit_kb)
VALUES (
    2,
    'max-podciag',
    'Maksymalna suma podciągu spójnego',
    'Dany jest niepusty ciąg N liczb całkowitych (1 <= N <= 200 000, -10^9 <= A_i <= 10^9). W pierwszym wierszu wejścia znajduje się liczba N, a w drugim N liczb ciągu pooddzielanych spacjami. Wypisz jedną liczbę całkowitą: maksymalną możliwą sumę niepustego spójnego podciągu.',
    1000,
    262144
)
ON CONFLICT (id) DO NOTHING;

SELECT setval(
    pg_get_serial_sequence('problems', 'id'),
    COALESCE((SELECT MAX(id) FROM problems), 1)
);

INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample)
VALUES
    (2, 1, '1 (przykład)', '2/1.in', '2/1.out', TRUE),
    (2, 2, '2 (wszystkie liczby ujemne)', '2/2.in', '2/2.out', FALSE),
    (2, 3, '3 (przepełnienie 32-bit int)', '2/3.in', '2/3.out', FALSE),
    (2, 4, '4 (pojedynczy element)', '2/4.in', '2/4.out', FALSE)
ON CONFLICT (problem_id, ordinal) DO NOTHING;
