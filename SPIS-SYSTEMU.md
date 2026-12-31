# Smooth

- Monitor Steam w pasku korzysta z dziennika fragmentów, manifestu i prędkości z logu klienta. Pomiędzy zapisami ogranicza szacunek z operacji dyskowych do ilości danych możliwej do pobrania. Działa również bez Smooth Shell.
- Rozwinięta pill pokazuje ikony klientów pobierania i postęp okien zgłoszony przez Windows. Gdy klient jest już na liście pobrań, pomija jego drugi wskaźnik systemowy. Kliknięcie prowadzi do okna aplikacji.

Wariant [damian5602/smooth](https://github.com/damian5602/smooth) bazuje na [Smooth 0.6.0 od fursonek i współtwórców](https://github.com/fursonek/smooth/commit/f8599a83c7216d11eca02cb884f4af203839281f). Źródła i licencje komponentów opisuje [README](README.md#credits).

## Pasek i aktualizacje

- Pasek synchronizuje animację warstwy Glass z menu Smooth Shell. Kliknięcie pulpitu zwija otwarte wyspy i menu bez zamykania ustawień.

- Widoczność wyspy „Zegar i stan” można zmieniać bez utraty jej pozycji. Tryb GPU z DXGI pomija zdarzenia ruchu kursora bez obrazu pulpitu.

- Silnik Liquid Glass w `compose/live` rysuje tło zainstalowanych modułów w ramach sesji przechwytywania danego monitora. Obsługuje tryby GPU i Nagrywanie, położenie okna, zakończenie modułu i liczbę aktywnych powierzchni w diagnostyce.
- W sesji bez Explorera, gdy Windows Graphics Capture odrzuci monitor, tryb GPU pobiera tekstury przez DXGI Desktop Duplication. Zachowuje wspólny renderer refrakcji i obsługę HDR.

- Moduł Smooth File Picker obsługuje wybór obrazu ikony oraz import i eksport ustawień TOML. Po wyłączeniu lub przy braku modułu pasek używa okien Windows.
- W sesji bez Explorera pasek zgłasza rezerwację ekranu do Smooth Recovery, przyjmuje aktualizacje ikon zasobnika oraz przekazuje Ctrl+Shift+Esc do włączonego Argusa. Picker może odpytać działający indeks przez potoki swojego procesu.

- Strona **System → Smooth Shell** otwiera zakładki modułów, wyglądu, aktualizacji i logowania w panelu [Smooth Shell](https://github.com/damian5602/smooth-shell). Moduł `shell_modules` obsługuje Arke, Argusa, widok zadań, pulpit i okno Uruchom. W sesji Smooth przekazuje też Ustawienia Windows i wycinanie ekranu do menedżera powłoki. Zasobnik i aktualizator paska pozostają częścią Smooth.
- Lista aplikacji reaguje na pokazywanie, ukrywanie i zamykanie okien przez WinEvent, również bez Explorera. Glass w trybie DXGI przechowuje na GPU ostatnią klatkę do odświeżania wysp i rozmycia przy nieruchomym tle.

- Windows wyświetla pasek z bieżących ustawień i zapisanych ikon przed uruchomieniem integracji. Plik `bar.cache` przechowuje kolejność aplikacji, przypięcia i ikony. Po starcie Smooth sprawdza otwarte okna, odświeża ikony i synchronizuje przypięcia z Eksploratorem, jeśli użytkownik nie ustawił własnych.

- Katalog `docs/releases/` zawiera osobny opis każdej wersji i zrzuty widoków po angielsku. Z tego opisu korzystają GitHub i okno nowości. README pokazuje aktualny wygląd aplikacji.

- Skrypt `scripts/package.ps1` tworzy instalator IExpress z tego samego pliku co aktualizacja. Przy pierwszej konfiguracji instalator wyświetla okno wyboru sprawdzania aktualizacji i opcjonalnych czytników temperatury AMD oraz sieci. Zadania czytników wymagają zgody administratora. Aktualizator paska nie zmienia tych zadań.

- Wyspy można rozmieścić ręcznie, zablokować lub przywrócić ich domyślne odstępy. Pasek uwzględnia szerokość monitora, przycisk Widoku zadań i ukryte drukarki.
- Okno wyświetlające pasek pozostawia piksel marginesu dla programów z animowanym tłem. Osobne okno odbiera kliknięcia do samej krawędzi. Zasobnik obsługuje klasyczne okno powiadomień Windows 10. Smooth ponawia prośby o brakujące ikony po starcie, po odzyskaniu zasobnika i po otwarciu szybkich ustawień. Uwzględnia okna odbierające tylko komunikaty.
- W Windows opcjonalny Notch zastępuje zwykły Pill łezką rozszerzającą się przy górnej krawędzi ekranu. Pozostaje przy krawędzi podczas rozwijania po najechaniu lub kliknięciu, przy zmianie utworu i przy powiadomieniach. Szerokość i wysokość kropli, widoczność kropki, opóźnienia, animację oraz osobne cienie kropli i pigułki można zmienić w sekcji „Pasek i wyspy → Pill / Notch”. W grze wyspa pozostaje u dołu.
- Pill łączy pobieranie, muzykę, druk 3D, minutnik i stoper. Każde pobranie można wybrać kółkiem, a aktywną pozycję wskazuje kropka. Przełączanie ma pierwszeństwo przed zmianą pulpitu i głośności. Regulację głośności kółkiem nad pill i zegarem można włączyć w sekcji „Pasek i wyspy → Pasek → Wyspy”. Pill otwiera się też po najechaniu, pokazuje postęp utworu, opcjonalne teksty z LRCLIB, sterowanie odtwarzaniem oraz zmiany Caps Lock, Num Lock i wyjścia audio.
- Kliknięcie powiadomienia w pill lub panelu otwiera powiązane okno albo link. Discord i inne aplikacje Electron z zarejestrowaną obsługą kliknięć mogą otworzyć konkretną rozmowę na podstawie identyfikatora powiadomienia. Przypomnienia kalendarza mają przycisk dołączania do spotkania, a minutnik można przedłużyć.
- Widoczność wysp i chowanie paska można ustawić dla każdego monitora. Pasek obsługuje przełączanie pulpitów kółkiem oraz przeciąganie plików na ikony aplikacji.
- Wygląd na Windows pozwala wybrać motyw klasyczny lub Glass niezależnie od trybu kolorów i źródła tła. Glass dodaje refleksy na krawędziach, przyciskach i przełącznikach oraz rozświetlenie pod kursorem. Przy tle „Tapeta” Glass załamuje obraz tapety wzdłuż zaokrąglonych brzegów. Dla tła „Na żywo” na Windows 11 Liquid Glass używa Direct2D i jednego z dwóch źródeł obrazu. Tryb GPU używa Windows Graphics Capture (30–265 FPS, HDR FP16), wyklucza Smooth ze zrzutów i nagrań i przed uruchomieniem sesji czeka na decyzję Windows o ukryciu ramki, także po powrocie z gry. Tryb „Nagrywanie” pobiera obszary pod wyspami i panelami przez systemową Lupę (8 bitów, limit 30–60 FPS, wolniej przy statycznym tle). Pasek i ustawienia pozostają widoczne na nagraniach. Oba tryby po utracie klatek ponawiają przechwytywanie i w grze działają tylko podczas wyświetlania powiadomienia. Przełącznik „Akcent na tle” pozwala wyłączyć zabarwienie szkła bez zmiany koloru kontrolek. Użytkownik reguluje przezroczystość tła od 5% do 100% niezależnie od rozmycia i siły refleksów. Styl spokojny i wyłączone animacje Windows wyłączają ruchome światło.
- Szybkie ustawienia mają konfigurowalne kafelki, wspólną jasność obsługiwanych monitorów i połączenia ze słuchawkami Bluetooth. Suwaki jasności, głośności ogólnej i poszczególnych aplikacji w mikserze pokazują procent, a podczas przeciągania uchwyt powiększa się i staje się półprzezroczysty. Windows animuje uchwyt, a Smooth przetwarza najnowszą pozycję kursora w rytmie 60 Hz. Pogoda pokazuje prognozę godzinową, UV, jakość powietrza oraz godziny wschodu i zachodu słońca.
- Wyspa aplikacji i lista pozostałych ikon pokazują postęp pierwszego aktywnego pobierania każdego klienta wokół jego otwartej lub przypiętej ikony. Przerywany pierścień oznacza nieznany procent. Ponowne przypięcie przywraca ukrytą aplikację.
- Widok pobierania zbiera postępy Steam i Epic, opcjonalnie lokalnego Web UI qBittorrent i rozszerzenia Chrome lub Edge przez Native Messaging. W sekcji „Integracje → Pobieranie” można włączyć odczyt bez rozszerzeń dla Firefoksa (`downloads.json` i `.part`) oraz Chrome, Edge, Brave, Opery i Opery GX (dzienniki `shared_proto_db` oraz pliki `.crdownload` lub `.opdownload` w folderze Pobrane). Obsługiwane są także dodatkowe profile GX. Pill pokazuje ikonę klienta i pozostały czas w godzinach. Dla pojedynczego pobierania Steam pierwszeństwo ma prędkość sieci z dziennika klienta.
- Wyspa baterii pokazuje najniższy poziom oraz ikony akcesoriów z poziomem do 15%. Przy ukrytej wyspie i włączonej opcji „Niski poziom baterii” ikony są widoczne w sekcji statusu. Kliknięcie otwiera listę urządzeń.
- Odczyty akcesoriów pochodzą z Bluetooth, Windows HID, XInput i zgodnych odbiorników Logitech HID++ 2.0. Plik `accessories.json` przechowuje nazwę, rodzaj i metodę odczytu. Lista pokazuje tylko urządzenia z aktualnym odczytem.
- Wyspę drukarek można automatycznie ukryć przy braku połączenia.
- Ustawienia Windows mają siedem rozwijanych grup (Ogólne, Pasek i wyspy, Wygląd, Panele, Powiadomienia i gry, Integracje, System), wyszukiwarkę obejmującą również zwinięte grupy i podgląd wyglądu paska. Szybkie ustawienia zasilania odczytują aktywny plan Windows i dostępne tryby. Próbnik pokazuje kolor obok kursora.
- Pasek sprawdza metadane wydań forka. Pill czeka na wybór „Zaktualizuj” lub „Odrzuć”. Kliknięcie wersji otwiera opis zmian z ilustracją. Odrzucenie dotyczy jednej wersji i nie blokuje ręcznej aktualizacji w ustawieniach. Po potwierdzeniu Smooth pobiera plik, sprawdza rozmiar, SHA-256 i wersję, pokazuje postęp i uruchamia nową kopię.

Powłoka Windows 11 w Rust. Obsługuje pasek na wielu monitorach, Start, przełączanie okien i panel główny.

## Diagnostyka

- Sekcja `startup` w `memory.json` zawiera czas od wejścia do aplikacji do wysłania pierwszej klatki (`first_submit_ms`), szacowany czas jej wyświetlenia po synchronizacji z DWM (`first_visible_ms`) i liczbę wczytanych ikon (`cached_icons`). Brak pomiaru oznaczony jest przez `null`.

- Polecenie `smooth.exe --diagnostics` wysyła żądanie do działającego paska. Plik `%LOCALAPPDATA%\Smooth\memory.json` zawiera liczniki procesu, rozmiary wybranych buforów modułów w bajtach oraz łączny czas CPU żywych wątków według nazwy w milisekundach. Pomiar odbywa się na żądanie, bez zapisu nazw plików lub treści powiadomień.

## Moduły

- **shell** obsługuje widoki, stan, sterowanie, zlecenia w tle, ustawienia i aktualizacje.
- **core** zawiera konfigurację, 40 katalogów językowych, wyszukiwanie, kalendarz i parsowanie danych.
- **platform** udostępnia funkcje Windows przez Win32 i WinRT, w tym okna, aplikacje, dźwięk, sieć, powiadomienia i indeksy plików.
- **compose** rysuje interfejs i podglądy okien. **shapes** definiuje kształty i kolory, a **motion** oblicza animacje.

## Linux

- `linux/monitor/` udostępnia okno GTK 3 z historią obciążenia CPU i GPU, widok tekstowy, JSON i strumień dla Waybara. Odczyty pochodzą z `/proc`, DRM, hwmon, powercap i opcjonalnie biblioteki NVML. Dostępność temperatur i mocy zależy od sterownika i uprawnień.
- `linux/package.sh` buduje wspólny pakiet monitora i Widoku zadań. `linux/launcher.py` w instalacji użytkownika sprawdza najnowsze wydanie na GitHubie przy starcie, najwyżej raz na dobę. Po weryfikacji wersji, archiwum i SHA-256 podmienia plik `smooth-linux.pyz` na kolejne uruchomienie. Automatyczne aktualizacje można wyłączyć. Pakiet `.deb` aktualizuje się przez menedżer pakietów.

- `linux/task-view/` zawiera samodzielny przycisk „Smooth · Widok zadań” do przypięcia do panelu. GNOME, KDE Plasma i Cinnamon udostępniają przegląd okien przez D-Bus. Xfce otwiera menu okien panelu. Uruchomienie przycisku nie wymaga działającego paska Windows ani procesu w tle.

## Pasek i skróty

- Przypięte aplikacje można grupować w foldery. Ikony pokazują nakładki Windows, licznik z tytułów komunikatorów Discord, RustCord i Telegram, aktywność mikrofonu i kamery oraz natywny postęp ITaskbarList3. Gdy brakuje liczby w tytule Discorda lub RustCord, pasek zlicza powiadomienia Windows i zasobnika. Aktywacja okna zeruje ten licznik. Operacje Eksploratora widać też w pill. Ctrl i kółko myszy regulują sesje dźwiękowe aplikacji. Pill przez 1,5 s pokazuje nazwę aplikacji i najwyższą odczytaną głośność sesji. Rozszerza się w stronę przeciwną do ikon aplikacji, a przy braku miejsca zachowuje widoczny procent.
- Przy ikonach gier Smooth pokazuje zabójstwa drużyn i czas odrodzenia w LoL z Live Client Data API oraz wynik CT/T i komunikat o rozpoczęciu następnej rundy lub odrodzeniu w CS2 z opcjonalnego Game State Integration. Przy ikonie CS2 widać też stan połączenia, menu gry, własną drużynę, numer rundy oraz kolorowe efekty podłożenia, wybuchu i rozbrojenia C4. Diagnostyka zapisuje stan odbiornika bez informacji o graczach.
- W automatycznym trybie gry powiadomienia Smooth pojawiają się bez dźwięku jako pojedyncza wyspa wyśrodkowana przy dolnej krawędzi ekranu z aktywną grą. Kliknięcia przechodzą do gry. Po zmianie aktywnego okna wraca zwykła obsługa powiadomień. Start otwierany klawiszem Win z gry od razu przyjmuje tekst, a w motywie Glass z tłem na żywo pasek i menu pojawiają się razem po przygotowaniu rozmycia lub pierwszej klatki GPU.
- Próbkowanie zasobów zależy od aktywności i widoczności. Podczas gry tryb oszczędzania ogranicza pracę w tle. Obsługiwane są odczyty mocy AMD Zen przez PawnIO oraz GPU przez ADL i NVML, ostrzeżenia temperatur i skoków użycia CPU lub RAM przez aplikacje.

- Rozwinięta wyspa stanu zachowuje nawigację między pogodą, szybkimi ustawieniami, dźwiękiem, zasilaniem i kalendarzem. Zaznaczenie przesuwa się między ikonami, a treść zmienia się z animacją. W trybie pływającym do nawigacji służy wyspa na pasku.

- Ustawienia wysp są rozwijane. Miniaturowy wykres CPU można wyłączyć niezależnie od historii w rozwiniętym panelu.
- „Ścisłe zastępowanie paska zadań” w ustawieniach ogólnych przejmuje pasek przed uruchomieniem integracji i włącza autostart. Smooth nasłuchuje zdarzeń Eksploratora i co sekundę sprawdza jego paski na wszystkich monitorach. Osobny proces nadzorujący ponawia uruchomienie również po wczesnej awarii. Po trzech kolejnych awariach lub po ręcznym zamknięciu przywraca pasek Windows. Eksplorator pozostaje powłoką systemu.
- Opcja „Uruchamiaj razem z Windows” korzysta z zadania przy logowaniu użytkownika bez podwyższania uprawnień. Gdy Windows odrzuci rejestrację, Smooth używa wpisu Run.
- Wyspa CPU pokazuje obciążenie i temperaturę CPU oraz opcjonalnie GPU. Smooth odczytuje oznaczone strefy termiczne procesora i dane karty graficznej z Windows. Na procesorach AMD Zen Smooth zapamiętuje wybór PawnIO w konfiguracji paska. Po jednorazowym zatwierdzeniu UAC w ustawieniach procesora Harmonogram zadań uruchamia przy logowaniu osobny czytnik Tctl z Program Files. Pasek działa ze zwykłymi uprawnieniami i może ponowić odczyt bez UAC. Wyłączenie PawnIO lub odinstalowanie Smooth usuwa zadanie i czytnik po zatwierdzeniu UAC. Instalacja brakującego sterownika wymaga potwierdzenia.
- Wykresy CPU, GPU i sieci pokazują czas i wartości ostatnich 60 pomiarów. Statystyki działają też na widocznym pasku podczas gry. Panel sieci przełącza się między pięcioma aplikacjami z największym pobieraniem w ostatniej minucie i bieżącymi prędkościami pobierania oraz wysyłania. Po jednorazowej konfiguracji z UAC Smooth uruchamia czytnik ETW z Harmonogramu zadań. Czytnik mierzy ruch co sekundę również przy zamkniętym panelu i podczas wyświetlania danych minutowych. Ostatnia próbka pozostaje w pamięci.
- Przypięcia, okna i powiadomienia RustCord korzystają z identyfikatora zainstalowanej aplikacji również po zmianie nazwy procesu przez aktualizator.
- Pigułka pokazuje pobieranie gier, procent i szacowany czas do końca, gdy są dostępne. Smooth sprawdza aktywne pobierania Steam co 2 s, pozostałe aktywne źródła co 750 ms, a przy braku pobrań co 5 s lub co 10 s podczas oszczędzania w grze. Epic 0.139.0 korzysta z kolejki i dziennika eglv2 oraz UI Automation. Moduł pobierania czyta lokalne manifesty i dzienniki Steam, Epic Games oraz Heroic, a dla wybranych innych klientów procent w tytule okna. Pasek pomija wspólny pakiet Steamworks. Postęp gry w Steam wynika z dziennika pobierania i manifestów. Przy jednej grze między zapisami dziennika Smooth oznacza szacunek na podstawie zapisów procesu Steam znakiem „≈”. Kliknięcie pigułki otwiera panel główny. Kliknięcie alertu przywołuje dostępne okno klienta. Alerty o ukończeniu i błędzie współdzielą kolejkę z drukarkami i respektują wyciszenie. Monitor można wyłączyć w sekcji Powiadomienia.
- Nowe powiadomienia w pill mają krótki wbudowany dźwięk i pojedynczy puls szkła. Tryb „Nie przeszkadzać” oraz sesja skupienia wyciszają sygnał. Spokojny styl i wyłączone animacje systemu pomijają puls.
- Panel powiadomień śledzi zmiany bazy powiadomień Windows i czyta ją w trybie tylko do odczytu. W Windows 10 i 11 co 1,5 s sprawdza metadane bazy i jej dziennika WAL. Po sygnale zapisu odczytuje listę od razu i ponawia próbę po 150 ms. W razie problemu pobiera listę przez systemowe API.
- Panel multimediów obsługuje sesje odtwarzania Windows, w tym Spotify. Pozwala wybrać sesję lub śledzić domyślną, sterować odtwarzaniem i przewijać, gdy aplikacja to umożliwia.
- Ustawienia działają w osobnym oknie Windows z zaokrąglonymi rogami bez cienia. Można je przesuwać i minimalizować. Wysokość dopasowuje się do dostępnego miejsca. Na niskim ekranie boczne menu ma własne przewijanie kółkiem i przyciski góra/dół. Zmiana aktywnego okna oraz otwarcie Startu lub widgetu pozostawiają ustawienia otwarte.
- Postęp indeksowania jest widoczny wyłącznie w ustawieniach wyszukiwarki.
- Menu Start i wyszukiwarka rozwijają się z paska ikon aplikacji, także przy otwieraniu klawiaturą.
- Widgety paska i pogoda rozwijają się w miejscu kliknięcia w stronę środka ekranu. Opcja „Pływające panele” pozwala wyświetlać je osobno.
- Kliknięcie daty lub godziny otwiera kalendarz w wyspie stanu. Lista dnia i szczegóły wydarzenia pozostają w tej samej wyspie. Panel powitalny zachowuje własny widok kalendarza.
- Win+X i prawy przycisk myszy na Start otwierają menu narzędzi systemowych Smooth z terminalem, ustawieniami, poleceniem Uruchom i opcjami zasilania.
- Win+Tab i przycisk obok Start przełączają Widok zadań w sesji Smooth Shell z włączonym modułem. Pasek wznawia gotowy proces modułu lub uruchamia nowy. Kliknięcie poza widokiem zamyka okno. Poza tym trybem skrót obsługuje Windows, a przycisk korzysta z Windows UI Automation.

## Dane i integracje

- Czytnik historii schowka czeka w tle na zwolnienie schowka przez inne aplikacje. Przy otwieraniu historii Smooth sprawdza też, czy Windows pominął powiadomienie o zmianie. Historia schowka obsługuje rozpoznawanie tekstu przez Windows OCR, kody QR dla linków i wygaszanie nieprzypiętych pozycji. W standardowej lokalizacji nowe zapisy zabezpiecza DPAPI. Własny katalog SMOOTH_HOME pozostaje przenośny. Udostępniony obraz pozostaje zwykłym plikiem PNG.
- Ustawienia prywatności umożliwiają eksport i import TOML. Połączenia kalendarzy, Home Assistant, drukarek, źródła AI i ustawienia czytników sprzętowych pozostają lokalne.

- Opcjonalne hooki Codex CLI i Claude Code przekazują do pill zakończenie tury i prośbę o zgodę, a w Claude także oczekiwanie na odpowiedź. Kliknięcie aktywuje rozpoznane okno terminala lub aplikacji. Hook przekazuje typ zdarzenia i uchwyt okna. Treść sesji pozostaje poza paskiem.
- Kreator Home Assistant w oknie ustawień wykrywa serwery przez Zeroconf (mDNS), umożliwia logowanie w przeglądarce z PKCE i automatycznie odnawia dostęp. Obsługuje też ręczny adres i token. Windows chroni dane dostępowe przez DPAPI dla użytkownika i adresu serwera.
- Przycisk „Edytuj encje” w widżecie i ustawieniach otwiera listę Home Assistant z wyszukiwaniem, dodawaniem, usuwaniem i zmianą kolejności. Wyspa pokazuje do sześciu kwadratowych kafelków, a pasek pokazuje stan pierwszej encji. Odczyt następuje przy otwarciu widżetu, potem co sekundę, a po zamknięciu co 10 sekund.
- Kliknięcie kafelka światła wywołuje w Home Assistant akcję włączenia lub wyłączenia wybranej lampy. Dla lamp z regulacją jasności kółko myszy zmienia ją co 5 punktów procentowych. Smooth łączy szybkie ruchy i ponownie odczytuje stan po wysłaniu polecenia. Pozostałe encje służą do odczytu.
- Monitor druku przechowuje historię temperatur dyszy i stołu, wyświetla dostępne numery warstw i miniaturę Moonraker. Powiadamia o przekroczeniu progów 25%, 50%, 75% i potwierdzonym zakończeniu.

- `scripts/discord_setup.py` obsługuje angielskie kategorie i kanały serwera (Information, Development, Community i Lounge), ikony oraz uprawnienia. Regulamin znajduje się w kanale start-here. Osobne webhooki GitHuba przekazują wydania, zgłoszenia i pull requesty. Skrypt `discord_credential.py` pozwala przechowywać token bota w Menedżerze poświadczeń Windows dla bieżącego użytkownika.

- Wyspa drukarek 3D obsługuje Moonraker i OctoPrint oraz monitoring przez moduł Plyline dla PrusaLink, Bambu Lab LAN, Creality OS, Duet i Repetier-Server. Na pasku pierwszeństwo ma drukująca drukarka, następnie wstrzymana i zgłaszająca błąd. Otwarty widżet zachowuje ręczny wybór. Kafelki pokazują stan urządzeń, a szczegóły obejmują postęp, czas, temperatury dyszy, stołu i komory, błędy i klatki z kamery JPEG lub MJPEG. Po potwierdzonym zakończeniu lub błędzie obserwowanego wydruku Smooth wyświetla jedno powiadomienie z nazwą urządzenia i nazwą pliku lub opisem awarii. Kliknięcie otwiera tę drukarkę. Dźwięk jest wyciszany w trybie skupienia i „Nie przeszkadzać”. Bazowanie XYZ w Moonraker i OctoPrint wymaga potwierdzenia i ponownego sprawdzenia gotowości drukarki. Odczyt stanu odbywa się co 30 s, przy pokazaniu paska i otwarciu widżetu, a w otwartym widżecie co 5 s. Klucze, hasła i kody LAN chroni Windows DPAPI.
- Domyślnie opcja „Szukaj plików” w menu Start korzysta z Windows Search. Smooth najpierw szuka w profilu użytkownika, a pozostałe miejsca na liście wyników uzupełnia z innych indeksowanych lokalizacji na dyskach stałych.
- Opcjonalny wbudowany indeks wyszukuje nazwy lokalnych plików i folderów. Po pełnym skanowaniu Smooth zapisuje skompresowany katalog w pliku `file-index.bin` chronionym przez Windows DPAPI. Katalogi odwołują się do rodziców przez numery wpisów. Wyszukiwanie używa jednego tymczasowego bufora do porównywania nazw bez rozróżniania wielkości liter i akcentów. Przy starcie Smooth sprawdza dyski w tle, zachowuje niezmienione wpisy z zapisanej kopii i śledzi zmiany przez powiadomienia Windows. Ręczne odświeżenie pomija zapisaną kopię. Wyłączenie indeksu lub wyszukiwania plików usuwa kopię.
- Słowa zapytania dotyczą nazw plików i folderów. Wykluczenia katalogów dotyczą pełnej ścieżki. Smooth pomija pojedyncze nazwy z błędnym UTF-16.
- Kalendarz łączy wydarzenia lokalne, pliki ICS i kalendarze CalDAV. Ustawienia obejmują wykrywanie kalendarzy na koncie, stan połączenia, widoczność, kolor i czas odświeżania. Można otworzyć szczegóły wydarzenia. Windows szyfruje hasła CalDAV dla użytkownika.
- Konfiguracja trafia do profilu użytkownika. Smooth korzysta też z danych pogodowych, GitHuba i lokalnych danych narzędzi AI.
