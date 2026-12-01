# Uruchomienie Sio3 na własnym komputerze

Poniższy przykład dotyczy Ubuntu 22.04/24.04. Aplikacja, baza i kolejka działają na tym samym komputerze; nie potrzebujesz zewnętrznego serwera. Windows: użyj Linuksa w maszynie wirtualnej; macOS: użyj maszyny wirtualnej z Linuksem. Sam projekt używa linuksowego narzędzia `isolate` i cgroups, więc nie wystarczy uruchomić go natywnie w Windows lub macOS. W maszynie wirtualnej wykonuj wszystkie poniższe polecenia w Linuksie.

## 1. Zainstaluj wymagane programy

W terminalu Ubuntu:

```bash
sudo apt update
sudo apt install -y build-essential git curl postgresql redis-server pkg-config libcap-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

Zainstaluj Node.js w wersji 20 lub nowszej (wraz z npm) według instrukcji ze strony https://nodejs.org/. Sprawdź `node --version` i `npm --version`.

Potrzebny jest także [isolate](https://github.com/ioi/isolate) z obsługą cgroups. Zainstaluj go i skonfiguruj zgodnie z instrukcją projektu dla swojej dystrybucji. Sio3 korzysta z `isolate --cg`, więc samo istnienie pliku wykonywalnego nie wystarczy: cgroups i uprawnienia muszą być prawidłowo skonfigurowane. Sprawdź ścieżkę poleceniem `command -v isolate`. Uruchom jako zwykły użytkownik poniższy test i usuń utworzony box:

```bash
isolate --cg --box-id=1 --init
isolate --cg --box-id=1 --cleanup
```

Jeśli test się nie powiedzie, skonfiguruj cgroups zgodnie z dokumentacją isolate przed kontynuowaniem. Nie uruchamiaj całej aplikacji jako root, aby obejść ten problem.

## 2. Przygotuj bazę i konfigurację

Włącz lokalne usługi:

```bash
sudo systemctl enable --now postgresql redis-server
```

Utwórz użytkownika i bazę (zastąp hasło własnym, prostym hasłem bez znaków specjalnych URL):

```bash
sudo -u postgres psql
```

W konsoli PostgreSQL:

```sql
CREATE USER judge_user WITH PASSWORD 'TwojeHaslo';
CREATE DATABASE judge_db OWNER judge_user;
\q
```

Przejdź do katalogu projektu `pw-judge`, skopiuj plik ustawień i otwórz go w edytorze:

```bash
cd /ścieżka/do/pw-judge
cp .env.example .env
nano .env
```

Ustaw `DATABASE_URL="postgres://judge_user:TwojeHaslo@localhost/judge_db"`, wpisując to samo hasło. Ustaw `LISTEN_ADDR="127.0.0.1:3000"`, żeby aplikacja była dostępna tylko na tym komputerze. Ustaw `ISOLATE_BIN` na wynik `command -v isolate`. `COOKIE_SECURE` zmień na `"true"` dopiero wtedy, gdy aplikacja będzie dostępna przez HTTPS. Pula sprawdzająca skaluje liczbę workerów automatycznie do liczby rdzeni CPU (`WORKER_MIN_COUNT` .. `WORKER_MAX_COUNT`, rezerwując piaskownice od `WORKER_BOX_ID`). Pozostałe wartości można zostawić bez zmian. Nie udostępniaj pliku `.env` (zalecane uprawnienia `chmod 600 .env`).

## 3. Zbuduj i uruchom

W katalogu `pw-judge`:

```bash
cd frontend
npm ci
npm run build
cd ..
cargo run --release
```

Pierwsza kompilacja może potrwać kilka minut i wymaga internetu. Aplikacja sama wykona migracje bazy i uruchomi proces sprawdzający. Otwórz **http://127.0.0.1:3000**. Pozostaw terminal otwarty; zatrzymasz aplikację przez Ctrl+C.

Przy pierwszym uruchomieniu utwórz konto administratora (w drugim terminalu, w katalogu projektu; polecenie zapyta o hasło, min. 10 znaków):

```bash
cargo run --release -- create-admin admin
```

Zaloguj się przyciskiem „Zaloguj” w prawym górnym rogu. Konta studentów zakładasz w menu wyboru grupy → „Użytkownicy…”: wklej listę loginów, a system wygeneruje hasła do przekazania (widoczne tylko raz; w razie potrzeby użyj „Nowe hasło”). Tym samym poleceniem `create-admin` ustawisz nowe hasło administratora, jeśli je zapomnisz.

Przy kolejnych uruchomieniach upewnij się, że PostgreSQL i Redis działają, przejdź do katalogu projektu i wykonaj `cargo run --release`. Po zmianach frontendu ponownie wykonaj `npm run build` w katalogu `frontend`.

## Gdy coś nie działa

- Błąd połączenia z PostgreSQL: sprawdź `systemctl status postgresql` i dane w `DATABASE_URL`.
- Błędy kolejki: sprawdź `systemctl status redis-server` oraz `redis-cli ping` (odpowiedź: `PONG`).
- Zgłoszenia kończą się błędem wewnętrznym: sprawdź komunikaty terminala, ścieżkę `ISOLATE_BIN` oraz test `isolate --cg` z kroku 1. Sprawdź też dostępność `/usr/bin/gcc` i `/usr/bin/g++`.
- Brak strony: wykonaj ponownie budowanie frontendu i uruchom backend z katalogu głównego projektu; ścieżki w `.env` są względne względem bieżącego katalogu.
- Zajęty port: zmień `LISTEN_ADDR`, np. na `127.0.0.1:3001`, i otwórz odpowiedni adres w przeglądarce.
