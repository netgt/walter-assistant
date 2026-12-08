# Quick Query

`walter-linux --quick` открывает небольшое прозрачное frameless окно по центру экрана. Внутри только одно поле ввода: без заголовка, панели и кнопок. Поле имеет чёрную рамку `#111` и не использует голубой focus ring, outline, shadow или цветную подложку; рамка сохраняется и вне фокуса.

- **Enter** — отправить запрос в беседу Home через общий `walterd`.
- **Escape** — закрыть без отправки.
- После подтверждения принятия запроса backend окно закрывается, не дожидаясь окончания модели. Невидимый lightweight quick process удерживает socket только до завершения запроса и затем завершается.
- При ошибке отправки текст остаётся в поле; повторный Enter повторяет запрос.
- При последующем открытии основного окна Home содержит шаги, reasoning, tools и результат. Если основное окно уже открыто, Quick/CLI events дополнительно передаются его GTK subscriber в реальном времени. Обычные GUI-запросы не дублируются; detached stream не помещается в offline queue.

Открытие и закрытие используют короткую fade+slide анимацию (140 мс). Если `gtk-enable-animations=false`, переход выполняется мгновенно. Анимации основного чата и панелей этот режим не меняет.

## Горячая клавиша

Walter не навязывает глобальный shortcut. В настройках niri/GNOME/KDE можно назначить команду:

```bash
walter-linux --quick
```

Quick Query входит в core package `walter-linux`; отдельный пакет не требуется.

## Niri

Чтобы compositor не рисовал собственную голубую focus ring поверх поля, используется window rule:

```kdl
window-rule {
    match app-id="dev.walter.app.quick"
    focus-ring { off; }
    border { off; }
    clip-to-geometry false
    background-effect {
        blur false
        xray false
    }
}
```

Правило влияет только на Quick Query. Основные окна Walter сохраняют обычное compositor-оформление.
