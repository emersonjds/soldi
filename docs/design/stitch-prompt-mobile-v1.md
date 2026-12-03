# Stitch prompt — Soldi mobile app (v1)

Base: `docs/design/tokens.md` (palette "Mel e menta", D51/D52/D54-D60) and the shipped web app (`web/`). This is the brief for the native/mobile app — same product, same API, a dedicated mobile shell instead of a stretched web page. Use it to generate screens in Stitch for the owner to review before anything is implemented (no code yet).

**Out of scope on purpose:** the web's "Modo planilha" (`PlanilhaView`, a dense multi-column grid-per-day table, `web/src/widgets/ledger/planilha.tsx`) is a wide-screen power-user view that does not fit a 390px phone — it stays web-only. The mobile app only gets the card-based "Lançamentos" list (screen 1.d below), which is already the default/narrow-screen view on web too.

```
Design "Soldi", a Brazilian personal-finance mobile app (iOS + Android, all copy in pt-BR, money in BRL like "R$ 1.842,10") that replaces a spreadsheet "thermometer": the month's running balance turns color by itself and a projection warns before the money runs out. It must feel like a premium Brazilian consumer fintech (Nubank/Inter-level polish), fast and tactile, native — NOT a web page in a WebView. Generate every screen at 390x844 (iOS-style safe areas, notch + home indicator). Light theme only, portrait only.

VISUAL LANGUAGE
- Canvas #FFFFFF. Cards #FFFFFF with a 1px #E6E7EA border or a soft shadow 0 4px 16px rgb(31 35 40 / .06), radius 16px, 20px padding, 16px gaps.
- One accent color "Mel e menta": primary/brand #357A6D (buttons, active tab, links, focus), brand-hover #2C6A5E, brand-soft #E6F1EE (tinted surfaces, active chip). Logo dots (left to right) #F2D38A #F2B48C #8CC5B0 #5FA894 #357A6D.
- Text #1F2328, secondary/caption #5F6670, border/divider #E6E7EA, muted surface #F3F4F2 (inputs, chips, segmented track).
- Income green #16A34A text #15803D on soft #DCFCE7. Expense/danger red #DC2626 text #9B2C2C on soft #FEE2E2. Destructive (delete, sair) #BA1A1A.
- Inter, tabular figures everywhere money appears. Money is the hero: big bold reais with SMALLER, lighter, RAISED cents (e.g. "R$ 5.304" + ",28" at ~55% size). Hero figure 40-48px, card figure 28px, row amount inherits body size.
- The thermometer: 5 tiers, ALWAYS a colored pill with its word, never color alone — Crítico #C94A4A (soft #FBE7E7), Atenção #DD7A4A (soft #FCEDE3), Apertado #D9A93A (soft #FBF3DC), Confortável #6FAE7F (soft #EAF4EC), Folga #357A6D (soft #E6F1EE).
- Category icon circles: 40px round, filled with the category's token color (cat-1..cat-24, warm ambers/oranges/blues/reds/purples/greens, see tokens.md), a white line icon centered. Subcategories wear the parent's color, no own picker.
- "Para onde foi a entrada" segmented bar: Contas (brand #357A6D), Guardado (#16A34A), Diário (#0891B2), Livre (muted track, 1px border), 12px tall, 4px rounded ends, legend with swatch + value + %.
- Components: native-feeling bottom sheets with a drag handle, segmented controls (pill, selected = brand fill, white text), day chips, round checkboxes, thin progress bars, status badges/pills, swipeable rows (swipe left on a lançamento row to reveal "Editar"/"Excluir"), hapt• tap feedback implied by subtle scale on press. Touch targets ≥ 44px, inputs ≥ 16px.

NAVIGATION
- Bottom tab bar, 5 items, icons + label, selected item text+icon in brand color, the rest muted-foreground: Mês (home), Para onde vai (donut icon), "+" center raised brand FAB (opens Lançar as a full-height bottom sheet), Economia (piggy bank icon), Ajustes (gear icon). Safe-area padding below the bar.
- Top of every tab: compact header — screen title left, avatar top-right (opens a small profile menu). "Mês" and "Meu ano" additionally show a month switcher pill "‹ Novembro 2026 ›" directly under the header, centered.
- Pull-to-refresh on every scrollable list. Content keeps bottom padding so the last row is never under the tab bar.

SCREENS

1. MÊS (home tab). Header "Olá, Emerson" + avatar, month switcher pill below. Stacked cards:
   a. Hero card: "Saldo hoje" "R$ 1.842,10" with tier pill "Confortável"; second line "Projetado no fim do mês R$ -312,40" with pill "Atenção"; the segmented "Para onde foi a entrada" bar with its legend below. A thin red/amber alert banner variant when a future day goes negative: "Dia 23 fica no vermelho: R$ -675,00 · Ver o dia ›".
   b. "Termômetro do mês" card: Entradas R$ 6.361,60 / Gastos R$ 4.256,50 / Resultado line, a 5-segment colored strip with a marker dot where today's balance sits.
   c. "Contas do mês" card: filter chips "Todas / Pendentes / Pagas", day chips with small dots for due days, rows = round checkbox (tap marks "Pago"), 40px category icon, name "Aluguel", caption "Vence dia 5" (or red clock + "Venceu em 5 nov" if overdue), amount right-aligned, status pill ("Pago" green / "Pagar" brand-soft / "Vencido" red on a lightly tinted row background).
   d. "Lançamentos" card: grouped by day with sticky-feeling day headers "Hoje, 10 nov" / "Ontem, 9 nov", the day's running balance as a small tier pill at the header's right. Row: 40px category icon circle, title, caption ("Diário" / "Conta" / "Entrada"), small series badge "↻ Saída · 3/12" when part of a repeating/installment series, amount (green "+" prefix for income, plain for spending). A future day shows muted "Previsto" rows with the projected balance. Footer link "Ver o mês inteiro ›".
   e. "Próximos meses" horizontal scroll: 12 month tiles, each with month label, projected end balance and a tier dot; the first red month gets a highlighted border; a link chip "Posso comprar isso? ›" at the end.
   f. "Para onde vai" mini card: top 4 spending categories, icon + name + amount + % + a thin bar in the category color, link "Ver tudo ›".
   g. "Economia" mini card: "Guardado R$ 5.416,53" plus the top 2 cofrinhos with a progress bar "R$ 3.200 de R$ 10.000 · 32%".
   Also show: a skeleton-loading state (shimmer cards) and an empty month state ("Nenhum lançamento ainda" illustration + "Lançar agora" button).

2. LANÇAR (full-height bottom sheet, drag handle, "Salvar" pinned in a footer that stays above the keyboard). Segmented "Entrada / Saída / Diário" at the top; big tappable amount field "R$ 184,31" with a numeric keypad; category chips in a horizontal wrap (icon circle + label, subcategories reachable via a "Ver mais" chip); date chips "Hoje / Ontem / Escolher data"; "Observação" text field; switch "Repetir" that reveals frequency chips "Mensal / Semanal / Anual / Diária" plus count chips "2x 3x 6x 12x Outro" and a helper line "12× R$ 39,90 · até out 2027"; switch "Parcelar" splitting a total, helper "10× R$ 100,00 (última R$ 100,01)"; link "Prefere uma conta fixa? Transformar em conta fixa ›".

3. EDITAR LANÇAMENTO DE UMA SÉRIE (bottom sheet): header "Parte de uma série de 12"; radio group "Só este / Este e os próximos" (a third "Toda a série" only when editing the first member); row "Meses na série" with +/- chips and helper "+3× R$ 99,90 · até jan 2028" or "Remove os 6 últimos"; date field with helper "Os próximos também vão para o dia 10." (for daily series: "Só este pode mudar de dia; os próximos ficam no mesmo dia."); toasts "Série ajustada para 6 meses" / "Série movida para o dia 10". A destructive "Excluir" footer action reuses the same scope radios in a confirmation sheet.

4. POSSO COMPRAR ISSO? (simulator, writes nothing): amount field, segmented "À vista / Parcelado" with an installment count stepper when parcelado, date picker; result card appears below with a before/after projected-balance mini chart for the next months and a verdict banner: green "Cabe no seu mês" or red "Em março você fica no vermelho: R$ -420,00".

5. PARA ONDE VAI (tab): month switcher pill; a donut chart card with the total "R$ 4.256,50" centered (hero-size money); legend rows below with icon, category name, amount, %, and a delta-vs-last-month badge ("+18%" red chip, "-6%" green chip); tapping a slice or legend row filters the lançamentos list beneath into that category's entries, with a "Ver todas as categorias" reset chip.

6. ECONOMIA / COFRINHOS (tab): hero "Guardado R$ 5.416,53"; a card per cofrinho (name, color dot, target amount, optional deadline, progress bar, "Faltam R$ 6.800 · R$ 566/mês até out 2027"), two round action buttons "Guardar" (brand) and "Resgatar" (outline); an "Sem objetivo" bucket card at the end; empty state illustration + "Criar cofrinho" button. A secondary "Meu ano" view (segmented toggle at the top of the tab) shows a 12-row year table with monthly Guardado totals and a running annual total.

7. AJUSTES (tab), grouped list with chevron rows:
   - Organização: Categorias, Contas fixas.
   - Termômetro: four amount inputs (−500 / 0 / 1.000 / 2.000) with a live 5-color strip preview; Saldo inicial; Moeda (Real selected, Dólar/Libra/Euro disabled with "em breve").
   - Aparência: paleta de cores (8 swatches: Mel e menta, Violeta, Ameixa, Índigo, Petróleo, Berinjela, Marinho, Floresta), tap applies instantly with a small preview chip.
   - Dados: "Apagar lançamentos" (mês / ano / tudo) with a typed confirmation ("digite APAGAR").
   - Ajuda: Como funciona, Tour de boas-vindas (replay).
   - Conta: Minha conta (nome, e-mail, senha), "Excluir conta" in red/destructive.
   - "Sair" as a plain red list row at the bottom, no card.

8. CONTAS FIXAS (pushed from Ajustes): list of recurring bills, icon + name + amount + "vence dia 5" + status chip "Ativa"/"Pausada"; swipe or a "⋮" row menu for "Pausar"/"Retomar"/"Editar"; a bottom sheet to add/edit (nome, valor fixo ou variável, dia do mês 1-31, categoria, repetir como parcelada opcional).

9. CATEGORIAS (pushed from Ajustes): sections by kind (Entrada / Conta / Diário / Economia), each category row with its color dot + icon + name, subcategories indented beneath with a connecting line; floating "+" opens a sheet asking "Categoria" or "Subcategoria"; row "⋮" menu "Editar / Excluir" (disabled with a tooltip-like note if the category already has entries and the target is Economia, D59).

10. ONBOARDING (first run, full screen, no tab bar yet): step 1 "Quanto você tem hoje?" (amount + date, brand illustration); step 2 "Suas contas fixas" (add rows inline, "Pular por agora" link); step 3 "Tudo pronto!" confirmation with a checkmark animation placeholder. Then a 4-card swipeable tour (Entradas, Saídas, Projeção, Economia) with simple flat line illustrations in the brand palette and page dots.

11. AUTH (full screen, no tab bar): Entrar (e-mail, senha, "Esqueci minha senha"), Criar conta, Redefinir senha flow ("Enviamos um link para seu e-mail"); tagline under the wordmark "Seu mês no verde."; inline field errors like "E-mail ou senha incorretos"; a subtle logo-dot decoration (the 5 brand dots) near the top.

12. NOTIFICAÇÕES (push permission + in-app list, mobile-only concept not on web today): a system permission priming screen ("Avisar quando um dia ficar no vermelho?" Ativar / Agora não) and a simple in-app list of past alerts (bill due soon, month went red, goal reached) each with icon, text, timestamp, grouped by day.

Keep one consistent native component system across all 12 screens (same card, chip, pill, sheet, button shapes everywhere); prefer clarity and hierarchy over decoration; every screen must read correctly with only system fonts if Inter fails to load.
```
