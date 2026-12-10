//! Lembretes e calendário: avisos na hora, repetições, adiar e apagar.
use super::*;

/// Lembretes vencidos: avisa e, se repetem, avança para a próxima vez no futuro; senão, saem.
/// Roda com a Ayla em segundo plano; os perdidos com o computador desligado avisam ao abrir.
pub async fn reminder_tick(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    let Some(state) = app.try_state::<Core>() else { return };
    let now = reminders::to_unix(reminders::now_local());
    let Ok(due) = state.store.lock().map(|db| db.reminders(Some(now)).unwrap_or_default()) else { return };
    if due.is_empty() {
        return;
    }
    let Ok(prefs) = state.prefs() else { return };
    let local_now = reminders::from_unix(now);
    for reminder in due {
        let repeat = reminders::Repeat::parse(&reminder.repeat);
        let start = reminders::from_unix(reminder.start);
        // Aviso antes do evento: diz quando ele é ("Dentista · hoje às 15:00"). Adiado, só o texto.
        let firing = reminders::next_alert(start, repeat, &reminder.alerts, reminders::from_unix(reminder.due) - chrono::Duration::seconds(1))
            .filter(|(alert, occurrence)| reminders::to_unix(*alert) == reminder.due && occurrence != alert);
        let body = match firing {
            Some((_, occurrence)) if reminder.all_day => format!("{} · {}", reminder.text, reminders::describe(occurrence, local_now).split(" às ").next().unwrap_or_default()),
            Some((_, occurrence)) => format!("{} · {}", reminder.text, reminders::describe(occurrence, local_now)),
            None => reminder.text.clone(),
        };
        // Só conta como avisado depois que o sistema aceitou a notificação; se falhou (ou a Ayla
        // fechou no meio), o lembrete fica para a próxima volta, no máximo a cada 30 s.
        {
            static TENTATIVAS: std::sync::Mutex<Option<std::collections::HashMap<String, std::time::Instant>>> = std::sync::Mutex::new(None);
            let recente = TENTATIVAS.lock().ok().and_then(|t| t.as_ref().and_then(|m| m.get(&reminder.id).copied())).is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(30));
            if recente { continue; }
            let (aviso, preferencias, texto, atrasado) = (app.clone(), prefs.clone(), body.clone(), now - reminder.due > 180);
            let saiu = tauri::async_runtime::spawn_blocking(move || notify::reminder(&aviso, &preferencias, &texto, atrasado)).await.unwrap_or(false);
            if let Ok(mut tentativas) = TENTATIVAS.lock() {
                let mapa = tentativas.get_or_insert_with(Default::default);
                if saiu { mapa.remove(&reminder.id); } else { mapa.insert(reminder.id.clone(), std::time::Instant::now()); continue; }
            }
            if !saiu { continue; }
        }
        let Ok(db) = state.store.lock() else { return };
        // Próximo aviso (outro aviso da mesma ocorrência ou da próxima repetição, contada do
        // início). Sem mais avisos, o item fica no calendário da Athena, sem novo aviso.
        let next = reminders::next_alert(start, repeat, &reminder.alerts, local_now).map(|(alert, _)| alert);
        match next {
            Some(next) => { let _ = db.reschedule_reminder(&reminder.id, reminders::to_unix(next)); }
            None => { let _ = db.mark_fired(&reminder.id); }
        }
    }
    let _ = app.emit("reminders-updated", ());
}

#[derive(serde::Serialize)]
pub struct ReminderView {
    pub id: String,
    pub text: String,
    pub due: i64,
    pub repeat: String,
    /// "amanhã às 09:00 (todo dia)".
    pub label: String,
}

#[tauri::command]
pub fn reminders_list(state: tauri::State<'_, Core>) -> Result<Vec<ReminderView>, String> {
    let now = reminders::now_local();
    let list = state.store.lock().map_err(|_| "Dados ocupados")?.reminders(None).map_err(|_| "Falha ao consultar lembretes")?;
    Ok(list.into_iter().map(|r| {
        let when = reminders::from_unix(r.due);
        let label = format!("{}{}", reminders::describe(when, now), reminders::repeat_label(reminders::Repeat::parse(&r.repeat), when));
        ReminderView { id: r.id, text: r.text, due: r.due, repeat: r.repeat, label }
    }).collect())
}

/// Item do calendário num dia (uma ocorrência; os que repetem aparecem em cada dia).
#[derive(serde::Serialize)]
pub struct CalendarItem {
    pub id: String,
    pub text: String,
    /// Dia desta ocorrência (AAAA-MM-DD) e hora (HH:MM; vazia no dia todo).
    pub date: String,
    pub time: Option<String>,
    pub repeat: String,
    pub notify: bool,
    /// Já avisou (único) ou ocorrência passada.
    pub past: bool,
    /// Início da série, para editar.
    pub start_date: String,
    /// "(todo dia)", "(toda segunda)"…
    pub repeat_label: String,
    /// Antecedências dos avisos, em minutos (0 = na hora).
    pub alerts: Vec<i64>,
    /// Último dia desta ocorrência (igual a `date` quando dura um dia só).
    pub end_date: String,
    /// Dias de cada ocorrência.
    pub days: i64,
    /// Período livre (folga, férias, descanso).
    pub free: bool,
}

/// Calendário da Athena entre `from` e `to` (AAAA-MM-DD): eventos e lembretes, e os dias com nota
/// do dia nas notas da própria Athena (os cofres e projetos ficam de fora).
#[tauri::command]
pub fn calendar_range(app: tauri::AppHandle, state: tauri::State<'_, Core>, from: String, to: String) -> Result<Value, String> {
    let day = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| "Data inválida".to_string());
    let (from, to) = (day(&from)?, day(&to)?);
    if to < from || (to - from).num_days() > 400 {
        return Err("Período inválido".into());
    }
    let now = reminders::now_local();
    let list = state.store.lock().map_err(|_| "Dados ocupados")?.events().map_err(|_| "Falha ao consultar o calendário")?;
    let mut items = Vec::new();
    for item in list {
        let start = reminders::from_unix(item.start);
        let repeat = reminders::Repeat::parse(&item.repeat);
        // Um período que começou antes de `from` e ainda continua também aparece.
        for when in reminders::spanning(start, repeat, item.days, from, to) {
            let last = when.date() + chrono::Duration::days(item.days - 1);
            items.push(CalendarItem {
                id: item.id.clone(), text: item.text.clone(), date: when.format("%Y-%m-%d").to_string(),
                time: (!item.all_day).then(|| when.format("%H:%M").to_string()), repeat: item.repeat.clone(), notify: item.notify,
                past: if item.days > 1 { last < now.date() } else { when < now }, start_date: start.format("%Y-%m-%d").to_string(),
                repeat_label: reminders::repeat_label(repeat, start).trim().to_string(), alerts: item.alerts.clone(),
                end_date: last.format("%Y-%m-%d").to_string(), days: item.days, free: item.free,
            });
        }
    }
    items.sort_by(|a, b| (&a.date, a.time.is_some(), &a.time).cmp(&(&b.date, b.time.is_some(), &b.time)));
    let notes_dir = state.athena_path(&state.prefs()?, "ayla")?;
    let notes: Vec<String> = from.iter_days().take_while(|d| *d <= to).map(|d| d.format("%Y-%m-%d").to_string())
        .filter(|d| notes_dir.join(format!("{d}.md")).is_file()).collect();
    // Feriados (nacionais, facultativos, do estado e da cidade da pessoa).
    let holidays = feriados::do_periodo(&app, &state, &state.prefs()?, from, to);
    Ok(json!({"items": items, "notes": notes, "holidays": holidays}))
}

/// Cria (sem `id`) ou edita um item do calendário. Com avisos, é um lembrete: cada aviso é uma
/// antecedência em minutos (0 = na hora; no dia todo, contada das 9h), em cada repetição. Editar vale
/// para a série inteira. Com `end_date` depois de `date`, é um período de dia todo (até 366 dias);
/// `free` marca folga, férias ou descanso.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn calendar_save(app: tauri::AppHandle, state: tauri::State<'_, Core>, id: Option<String>, text: String, date: String, end_date: Option<String>, time: Option<String>, repeat: String, alerts: Vec<i64>, free: Option<bool>) -> Result<(), String> {
    use tauri::Emitter;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 200 {
        return Err("Escreva o que é (até 200 caracteres)".into());
    }
    let date = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| "Data inválida")?;
    let days = match end_date.as_deref().filter(|e| !e.is_empty()) {
        Some(end) => (chrono::NaiveDate::parse_from_str(end, "%Y-%m-%d").map_err(|_| "Data final inválida")? - date).num_days() + 1,
        None => 1,
    };
    if !(1..=366).contains(&days) {
        return Err("O último dia precisa ser o primeiro ou depois dele (até 366 dias)".into());
    }
    // Vários dias: sempre dia todo.
    let all_day = days > 1 || time.as_deref().is_none_or(str::is_empty);
    let clock = if all_day { chrono::NaiveTime::from_hms_opt(9, 0, 0) } else { chrono::NaiveTime::parse_from_str(time.as_deref().unwrap_or_default(), "%H:%M").ok() }
        .ok_or("Hora inválida")?;
    let kind = reminders::Repeat::parse(&repeat);
    if kind.as_str() != repeat {
        return Err("Repetição inválida".into());
    }
    let mut alerts = alerts;
    alerts.sort_unstable();
    alerts.dedup();
    if alerts.len() > 5 || alerts.iter().any(|m| !(0..=reminders::MAX_ALERT_MINUTES).contains(m)) {
        return Err("Avisos inválidos (até 5, de na hora até 365 dias antes)".into());
    }
    let start = date.and_time(clock);
    let next = reminders::next_alert(start, kind, &alerts, reminders::now_local() - chrono::Duration::seconds(1)).map(|(alert, _)| alert);
    let db = state.store.lock().map_err(|_| "Dados ocupados")?;
    let previous = match &id {
        Some(id) => Some(db.events().map_err(|_| "Falha ao consultar o calendário")?.into_iter().find(|r| &r.id == id).ok_or("Item não encontrado")?),
        None => None,
    };
    let item = store::Reminder {
        id: id.unwrap_or_else(store::id), text: text.to_string(), due: reminders::to_unix(next.unwrap_or(start)), repeat: kind.as_str().into(),
        conversation_id: previous.and_then(|p| p.conversation_id), start: reminders::to_unix(start), all_day, notify: !alerts.is_empty(),
        fired: !alerts.is_empty() && next.is_none(), alerts, days, free: free.unwrap_or(false),
    };
    db.save_event(&item).map_err(|_| "Não foi possível guardar no calendário")?;
    let _ = app.emit("reminders-updated", ());
    Ok(())
}

#[tauri::command]
pub fn reminder_delete(app: tauri::AppHandle, state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    use tauri::Emitter;
    state.store.lock().map_err(|_| "Dados ocupados")?.delete_reminder(&id).map_err(|_| "Falha ao cancelar o lembrete")?;
    let _ = app.emit("reminders-updated", ());
    Ok(())
}

/// Adia a próxima vez (a partir de agora, se já tiver passado).
#[tauri::command]
pub fn reminder_snooze(app: tauri::AppHandle, state: tauri::State<'_, Core>, id: String, minutes: i64) -> Result<(), String> {
    use tauri::Emitter;
    if !(1..=7 * 24 * 60).contains(&minutes) {
        return Err("Adiamento inválido".into());
    }
    let db = state.store.lock().map_err(|_| "Dados ocupados")?;
    let current = db.reminders(None).map_err(|_| "Falha ao consultar lembretes")?.into_iter().find(|r| r.id == id).ok_or("Lembrete não encontrado")?;
    let now = reminders::to_unix(reminders::now_local());
    db.reschedule_reminder(&id, current.due.max(now) + minutes * 60).map_err(|_| "Falha ao adiar o lembrete")?;
    let _ = app.emit("reminders-updated", ());
    Ok(())
}
