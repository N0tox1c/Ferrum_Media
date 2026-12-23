# R00 – независимое ревью (Astra 6.2), 22.12.2026

Пять направлений разработки и отдельный рецензент, не писавший код. Рецензент проверил реальные исходники, выборочные локальные Python-регрессии и отказ FULL на текущем seed.

## Findings and disposition

- P1: проверка release gate не связывала данные происхождения и runtime-вывод с точной версией 9.1; исправлено. Требуется утверждённый hash denominator, SOURCE_VERIFIED lock, archive/key/signature hashes, source/revision, frozen build provenance, exact 9.1 CLI snapshot, build binary SHA и raw command logs. Результат EVIDENCE_CONSISTENT не авторизует выпуск. Тест 7.1.6 как эталона отрицательный.
- P1: перенос требования в несуществующий gate мог исключить его из расчёта; исправлено. Регрессия unknown R99 проверена.
- P2: ответ help другой реализации мог быть принят; исправлено, сравнивается имя/псевдоним, фактический argv и вывод; добавлены проверки.
- P0: промежуточный diff перезаписывал переменную denominator raw при проверке raw stdout/stderr. Исправлено: отдельный raw_log, SHA denominator сохранён до возврата; synthetic positive graph PASS.
- P1: счётчик help не доказывал наличие каждой команды. Исправлено: expected selectors определяются из каталогов, каждый ключ/argv и raw heading проверяются, отсутствие команды отвергается.
- P2: CI мог молча пропустить тест при отсутствии GnuPG. Исправлено: отсутствие gpg/gpgconf — NOT_RUN и nonzero на foundation.
- Уточнена связь capture host с frozen profile/build provenance. Физический target и реальный device acceptance требуют независимого job; host metadata не заменяет эти доказательства.

## Review result

Рецензент повторно подтвердил устранение unknown gate и wrong header; отдельно проверил исправления raw hash и проверку перечня справок. Дополнительных P0/P1 в ограниченном срезе не обнаружил. Не подтвердил реальный FFmpeg 9.1, Rust, GnuPG positive fixture, мобильные/аппаратные платформы. **R00 PARTIAL, R01 OPEN.** Ограничение upstream component help (некоторые протоколы не выдают распознаваемую справку) сохранено: нужна отдельная independently reviewed source proof policy, не ложный PASS.

External trust policy: человек/доверенная инфраструктура должны подтвердить действительный подписанный источник, freeze, reviewer/owner authorization, реальные проверки и полноту каталога. Hash consistency не доказывает существенное качество или разрешение выпуска.
