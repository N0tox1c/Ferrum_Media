# R00 / каталоги установленного эталона

COMPAT-01, PLAT-01. Только квалификационные инструменты Python; Rust-продукт этот файл не включает. Новый пустой путь обязателен.

Команда для контролируемой сборки: `python3 tools/reference_snapshot.py --binary /abs/to/ffmpeg --output snapshot-dir --profile linux-reference --expected-binary-sha256 "$APPROVED_SHA256" --all-help`. Требуется ранее проверенный SHA бинарника, не исходного архива.

Разведочный smoke: `python3 tools/reference_snapshot.py --binary /usr/bin/ffmpeg --output smoke-dir --profile unrelated-local --allow-mismatch-smoke --all-help --help-limit 8`. Тесты: `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tests -p test_reference_snapshot.py -v`.

snapshot.json: schema_version, reference (точный version token, исполняемый файл и SHA), profile (заявленная метка, ОС и архитектура), commands (argv, код, статус, отдельные raw stdout/stderr с SHA, длиной, путём), catalogs (имена, псевдонимы, flags, направления, описания и строки; незнакомое в parse_gaps), help, complete_scope, complete, issues, limits. Состав опроса: версия, buildconf; 11 отдельно сохранённых списков, full help, форматы пикселей и семплов, channel layouts и dispositions. Компонентная справка: encoder, decoder, muxer, demuxer, filter, bsf, protocol; устройства через muxer/demuxer; первый alias на группу; отдельного селектора help для списка hwaccels или codec descriptor нет. Некоторым протоколам CLI справку не выдаёт даже с rc=0: это не PASS. Каждый процесс и весь сбор ограничены по времени и байтам; усечённый вывод — только префикс. Подстановки команд/URL и реальные медиа не исполняются.

0 = полный снимок заявленных CLI-запросов для точного version token 9.1, совпавшего binary SHA и всех перечисленных selectors; 3 = сохранён неполный/нецелевой отчёт; 2 = ошибка аргументов/файлов. Ни одно значение не закрывает R00: нужна отдельная source→build-проверка, зависимости и профиль, корреляция исходных отключённых регистраций и независимая приёмка. Установленный 7.1.6-0+deb13u1 — только unrelated smoke. Реальный вывод 11 команд был разобран без пропущенных строк; R00 для 9.1: NOT_RUN. Семь unit-тестов PASS (root integration, включая регрессию независимого review на неверное имя в справке).

Root smoke: installed 7.1.6-0+deb13u1 only, 26 commands: 11 catalogue listings and 8 help selectors (of 1967 discovered); 0 reported issues, raw hashes verified, exit 3, complete=false. Official 9.1 NOT_RUN.

Примечание: help heading должен идентифицировать соответствующее имя или перечисленный alias; неизвестные/другие заголовки остаются неподтверждёнными. Некоторые корректные компоненты upstream не имеют распознаваемой CLI-справки; снимок тогда неполный, пока не добавлена отдельно проверяемая source evidence policy.
