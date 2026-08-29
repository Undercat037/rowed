use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, Result};
use std::env;
use std::io::{self, Write};
use std::path::Path;

struct ColumnInfo {
    name: String,
    col_type: String,
    notnull: bool,
    pk: bool,
    dflt: Option<String>,
}

fn main() -> Result<()> {
    let db_path = parse_db_arg();

    let path = Path::new(&db_path);
    if path.is_dir() {
        eprintln!("Помилка: '{}' - це директорія, а не файл бази даних", db_path);
        std::process::exit(1);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            eprintln!("Помилка: директорія '{}' не існує", parent.display());
            std::process::exit(1);
        }
    }
    let existed = path.exists();

    let conn = Connection::open(&db_path)?;
    if existed {
        println!("База даних: {}", db_path);
    } else {
        println!("Файл '{}' не знайдено - створено нову базу даних.", db_path);
    }

    loop {
        println!("\n[1] Таблиці  [2] Створити таблицю  [3] Видалити таблицю  [4] SQL-запит  [0] Вихід");
        print!("> ");
        io::stdout().flush().unwrap();

        let mut choice = String::new();
        io::stdin().read_line(&mut choice).unwrap();

        match choice.trim() {
            "1" => tables_menu(&conn)?,
            "2" => create_table(&conn)?,
            "3" => drop_table(&conn)?,
            "4" => run_sql(&conn)?,
            "0" => break,
            _ => println!("Невірне введення"),
        }
    }
    Ok(())
}

// ---------- Аргументи командного рядка ----------

fn parse_db_arg() -> String {
    let args: Vec<String> = env::args().collect();
    let mut db = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--db" {
            if i + 1 < args.len() {
                db = Some(args[i + 1].clone());
                i += 2;
                continue;
            } else {
                eprintln!("Помилка: після --db потрібно вказати ім'я файлу");
                std::process::exit(1);
            }
        } else if let Some(rest) = args[i].strip_prefix("--db=") {
            db = Some(rest.to_string());
        }
        i += 1;
    }
    match db {
        Some(d) => d,
        None => {
            eprintln!("Використання: db-editor --db <file-name.db>");
            std::process::exit(1);
        }
    }
}

// ---------- Таблиці ----------

fn list_tables(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut tables = Vec::new();
    for r in rows {
        tables.push(r?);
    }
    Ok(tables)
}

fn tables_menu(conn: &Connection) -> Result<()> {
    let tables = list_tables(conn)?;
    if tables.is_empty() {
        println!("У базі немає таблиць. Створіть таблицю (пункт 2 у головному меню).");
        return Ok(());
    }

    println!("\nТаблиці:");
    for (i, t) in tables.iter().enumerate() {
        println!("  {}) {}", i + 1, t);
    }
    let choice = prompt("Виберіть таблицю (номер, Enter - назад): ");
    if choice.is_empty() {
        return Ok(());
    }
    let idx: usize = match choice.parse::<usize>() {
        Ok(n) if n >= 1 && n <= tables.len() => n - 1,
        _ => {
            println!("Невірний номер");
            return Ok(());
        }
    };
    table_menu(conn, tables[idx].clone())
}

fn table_menu(conn: &Connection, table: String) -> Result<()> {
    let mut table = table;
    loop {
        println!("\nТаблиця: {}", table);
        println!("[1] Список  [2] Додати  [3] Редагувати запис  [4] Видалити запис");
        println!("[5] Редагувати стовпець  [6] Схема  [7] Експорт у CSV  [8] Імпорт з CSV");
        println!("[9] Перейменувати таблицю  [0] Назад");
        print!("> ");
        io::stdout().flush().unwrap();

        let mut choice = String::new();
        io::stdin().read_line(&mut choice).unwrap();

        match choice.trim() {
            "1" => list_records(conn, &table)?,
            "2" => add_record(conn, &table)?,
            "3" => edit_record(conn, &table)?,
            "4" => delete_record(conn, &table)?,
            "5" => edit_column(conn, &table)?,
            "6" => show_schema(conn, &table)?,
            "7" => export_csv(conn, &table)?,
            "8" => import_csv(conn, &table)?,
            "9" => {
                if let Some(new_name) = rename_table(conn, &table)? {
                    table = new_name;
                }
            }
            "0" => break,
            _ => println!("Невірне введення"),
        }
    }
    Ok(())
}

// ---------- Перейменування таблиці ----------

fn rename_table(conn: &Connection, table: &str) -> Result<Option<String>> {
    let new_name = prompt(&format!(
        "Нове ім'я для таблиці '{}' (Enter - скасувати): ",
        table
    ));
    if new_name.is_empty() {
        return Ok(None);
    }
    if new_name == table {
        println!("Ім'я не змінилося");
        return Ok(None);
    }

    let existing = list_tables(conn)?;
    if existing.iter().any(|t| t == &new_name) {
        println!("Таблиця з ім'ям '{}' вже існує", new_name);
        return Ok(None);
    }

    conn.execute(
        &format!(
            "ALTER TABLE {} RENAME TO {}",
            quote_ident(table),
            quote_ident(&new_name)
        ),
        [],
    )?;
    println!("Таблицю '{}' перейменовано на '{}'", table, new_name);
    Ok(Some(new_name))
}

fn create_table(conn: &Connection) -> Result<()> {
    let name = prompt("Ім'я нової таблиці: ");
    if name.is_empty() {
        return Ok(());
    }

    println!("Додавання стовпців. Формат: ім'я тип [опції], наприклад: name TEXT NOT NULL");
    println!("Доступні типи: INTEGER, TEXT, REAL, BLOB, NUMERIC");
    println!("Порожній рядок - завершити введення стовпців");
    println!("(стовпець id INTEGER PRIMARY KEY AUTOINCREMENT додається автоматично)");

    let mut columns: Vec<String> = vec!["id INTEGER PRIMARY KEY AUTOINCREMENT".to_string()];

    loop {
        let col_def = prompt("Стовпець: ");
        if col_def.is_empty() {
            break;
        }
        columns.push(col_def);
    }

    if columns.len() == 1 {
        println!("Потрібен хоча б один стовпець крім id");
        return Ok(());
    }

    let sql = format!("CREATE TABLE {} ({})", quote_ident(&name), columns.join(", "));
    conn.execute(&sql, [])?;
    println!("Таблицю '{}' створено!", name);
    Ok(())
}

fn drop_table(conn: &Connection) -> Result<()> {
    let tables = list_tables(conn)?;
    if tables.is_empty() {
        println!("Немає таблиць для видалення");
        return Ok(());
    }
    println!("\nТаблиці:");
    for (i, t) in tables.iter().enumerate() {
        println!("  {}) {}", i + 1, t);
    }
    let choice = prompt("Яку видалити (номер, Enter - скасувати): ");
    if choice.is_empty() {
        return Ok(());
    }
    let idx: usize = match choice.parse::<usize>() {
        Ok(n) if n >= 1 && n <= tables.len() => n - 1,
        _ => {
            println!("Невірний номер");
            return Ok(());
        }
    };
    let table = &tables[idx];
    let confirm = prompt(&format!(
        "Точно видалити таблицю '{}' з усіма даними? (y/N): ",
        table
    ));
    if confirm.trim().to_lowercase() != "y" {
        println!("Скасовано");
        return Ok(());
    }
    conn.execute(&format!("DROP TABLE {}", quote_ident(table)), [])?;
    println!("Таблицю '{}' видалено", table);
    Ok(())
}

// ---------- Схема ----------

fn get_columns(conn: &Connection, table: &str) -> Result<Vec<ColumnInfo>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote_ident(table)))?;
    let rows = stmt.query_map([], |row| {
        Ok(ColumnInfo {
            name: row.get(1)?,
            col_type: row.get(2)?,
            notnull: row.get::<_, i32>(3)? != 0,
            dflt: row.get(4)?,
            pk: row.get::<_, i32>(5)? != 0,
        })
    })?;
    let mut cols = Vec::new();
    for r in rows {
        cols.push(r?);
    }
    Ok(cols)
}

fn find_pk_col(cols: &[ColumnInfo]) -> Option<&ColumnInfo> {
    cols.iter().find(|c| c.pk)
}

fn show_schema(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    println!("\nСхема таблиці {}:", table);
    println!(
        "{:<20} | {:<15} | {:<8} | {:<8} | {}",
        "COLUMN", "TYPE", "NOT NULL", "PK", "DEFAULT"
    );
    println!("{:-<70}", "");
    for c in &cols {
        println!(
            "{:<20} | {:<15} | {:<8} | {:<8} | {}",
            c.name,
            c.col_type,
            if c.notnull { "YES" } else { "NO" },
            if c.pk { "YES" } else { "NO" },
            c.dflt.clone().unwrap_or_else(|| "-".to_string())
        );
    }
    Ok(())
}

// ---------- Редагування стовпців (TYPE / NOT NULL / PK / DEFAULT) ----------

fn edit_column(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    if cols.is_empty() {
        println!("У таблиці немає стовпців");
        return Ok(());
    }

    println!("\nСтовпці таблиці {}:", table);
    for (i, c) in cols.iter().enumerate() {
        println!(
            "  {}) {} {} {}{}{}",
            i + 1,
            c.name,
            c.col_type,
            if c.notnull { "NOT NULL " } else { "" },
            if c.pk { "PK " } else { "" },
            c.dflt
                .as_deref()
                .map(|d| format!("DEFAULT {}", d))
                .unwrap_or_default()
        );
    }
    let choice = prompt("Який стовпець редагувати (номер, Enter - скасувати): ");
    if choice.is_empty() {
        return Ok(());
    }
    let idx: usize = match choice.parse::<usize>() {
        Ok(n) if n >= 1 && n <= cols.len() => n - 1,
        _ => {
            println!("Невірний номер");
            return Ok(());
        }
    };

    println!(
        "Редагування стовпця '{}'. Enter - залишити без змін.",
        cols[idx].name
    );

    let new_type_in = prompt(&format!("Тип [{}]: ", cols[idx].col_type));
    let new_type = if new_type_in.is_empty() {
        cols[idx].col_type.clone()
    } else {
        new_type_in
    };

    let notnull_in = prompt(&format!(
        "NOT NULL зараз: {} - змінити? (y/n, Enter - не змінювати): ",
        if cols[idx].notnull { "так" } else { "ні" }
    ));
    let new_notnull = match notnull_in.to_lowercase().as_str() {
        "y" => true,
        "n" => false,
        _ => cols[idx].notnull,
    };

    let dflt_prompt = format!(
        "DEFAULT зараз: {} - нове значення (Enter - не змінювати, 'null' - прибрати): ",
        cols[idx].dflt.clone().unwrap_or_else(|| "немає".to_string())
    );
    let dflt_in = prompt(&dflt_prompt);
    let new_dflt = if dflt_in.is_empty() {
        cols[idx].dflt.clone()
    } else if dflt_in.eq_ignore_ascii_case("null") {
        None
    } else {
        Some(dflt_in)
    };

    let pk_in = prompt(&format!(
        "PK зараз: {} - зробити цей стовпець єдиним PRIMARY KEY? (y/n, Enter - не змінювати): ",
        if cols[idx].pk { "так" } else { "ні" }
    ));
    let make_pk = match pk_in.to_lowercase().as_str() {
        "y" => Some(true),
        "n" => Some(false),
        _ => None,
    };

    let orig_sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name=?1",
            params![table],
            |row| row.get(0),
        )
        .ok();
    let had_autoincrement = orig_sql
        .as_deref()
        .map(|s| s.to_uppercase().contains("AUTOINCREMENT"))
        .unwrap_or(false);

    let mut new_col_defs = Vec::new();
    for (i, c) in cols.iter().enumerate() {
        let is_edited = i == idx;
        let col_type = if is_edited { new_type.clone() } else { c.col_type.clone() };
        let notnull = if is_edited { new_notnull } else { c.notnull };
        let dflt = if is_edited { new_dflt.clone() } else { c.dflt.clone() };
        let pk = match make_pk {
            Some(true) => is_edited,
            Some(false) => {
                if is_edited {
                    false
                } else {
                    c.pk
                }
            }
            None => c.pk,
        };

        let mut def = format!("{} {}", quote_ident(&c.name), col_type);
        if pk {
            def.push_str(" PRIMARY KEY");
            if had_autoincrement && c.pk && col_type.to_uppercase().contains("INT") {
                def.push_str(" AUTOINCREMENT");
            }
        }
        if notnull {
            def.push_str(" NOT NULL");
        }
        if let Some(d) = &dflt {
            def.push_str(&format!(" DEFAULT {}", d));
        }
        new_col_defs.push(def);
    }

    let pk_count = new_col_defs.iter().filter(|d| d.contains("PRIMARY KEY")).count();
    if pk_count > 1 {
        println!("Помилка: більше одного PRIMARY KEY не допускається. Спочатку зніміть PK з іншого стовпця.");
        return Ok(());
    }

    let tmp_table = format!("{}_new_tmp", table);
    let col_names: Vec<String> = cols.iter().map(|c| quote_ident(&c.name)).collect();

    println!(
        "\nУВАГА: SQLite не підтримує пряму зміну стовпців. Таблицю буде пересоздано\n\
         (нова схема, копіювання даних, заміна старої таблиці). Складені PRIMARY KEY,\n\
         UNIQUE, CHECK та зовнішні ключі, якщо вони були задані вручну через SQL, не збережуться -\n\
         лише те, що видно у стовпцях (TYPE, NOT NULL, PK, DEFAULT)."
    );
    let confirm = prompt("Продовжити? (y/N): ");
    if confirm.trim().to_lowercase() != "y" {
        println!("Скасовано");
        return Ok(());
    }

    let script = format!(
        "BEGIN TRANSACTION;\n\
         CREATE TABLE {tmp} ({defs});\n\
         INSERT INTO {tmp} ({names}) SELECT {names} FROM {tbl};\n\
         DROP TABLE {tbl};\n\
         ALTER TABLE {tmp} RENAME TO {tbl};\n\
         COMMIT;",
        tmp = quote_ident(&tmp_table),
        defs = new_col_defs.join(", "),
        names = col_names.join(", "),
        tbl = quote_ident(table),
    );

    match conn.execute_batch(&script) {
        Ok(_) => println!("Стовпець '{}' оновлено.", cols[idx].name),
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK;");
            println!("Помилка при зміні стовпця: {}", e);
        }
    }
    Ok(())
}

// ---------- CRUD ----------

fn add_record(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    let mut names = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    for c in &cols {
        if c.pk && c.col_type.to_uppercase() == "INTEGER" {
            continue;
        }
        let input = prompt(&format!(
            "{} ({}){}: ",
            c.name,
            c.col_type,
            if c.notnull { " *" } else { "" }
        ));
        if input.is_empty() {
            if c.notnull && c.dflt.is_none() {
                println!("Поле обов'язкове, додавання скасовано");
                return Ok(());
            }
            values.push(Value::Null);
        } else {
            values.push(coerce_value(&input, &c.col_type));
        }
        names.push(quote_ident(&c.name));
    }

    if names.is_empty() {
        conn.execute(&format!("INSERT INTO {} DEFAULT VALUES", quote_ident(table)), [])?;
        println!("Додано!");
        return Ok(());
    }

    let placeholders: Vec<String> = (1..=names.len()).map(|i| format!("?{}", i)).collect();
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({})",
        quote_ident(table),
        names.join(", "),
        placeholders.join(", ")
    );
    conn.execute(&sql, params_from_iter(values))?;
    println!("Додано!");
    Ok(())
}

fn list_records(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    let col_names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
    let select_cols = col_names
        .iter()
        .map(|c| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!("SELECT {} FROM {}", select_cols, quote_ident(table));
    let mut stmt = conn.prepare(&sql)?;
    let n = col_names.len();

    let rows = stmt.query_map([], |row| {
        let mut vals = Vec::with_capacity(n);
        for i in 0..n {
            let v: Value = row.get(i)?;
            vals.push(value_to_string(&v));
        }
        Ok(vals)
    })?;

    print_row(&col_names);
    println!("{:-<80}", "");
    let mut count = 0;
    for r in rows {
        print_row(&r?);
        count += 1;
    }
    println!("\nВсього записів: {}", count);
    Ok(())
}

fn edit_record(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    let pk_col = find_pk_col(&cols);
    let pk_name = pk_col.map(|c| c.name.clone()).unwrap_or_else(|| "rowid".to_string());
    let pk_type = pk_col.map(|c| c.col_type.clone()).unwrap_or_else(|| "INTEGER".to_string());

    let id_input = prompt(&format!("{} запису для редагування: ", pk_name));
    if id_input.is_empty() {
        return Ok(());
    }
    let id_value = coerce_value(&id_input, &pk_type);

    let select_cols = cols
        .iter()
        .map(|c| quote_ident(&c.name))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT {} FROM {} WHERE {} = ?1",
        select_cols,
        quote_ident(table),
        quote_ident(&pk_name)
    );
    let mut stmt = conn.prepare(&sql)?;
    let n = cols.len();

    let current: Option<Vec<Value>> = stmt
        .query_row(params![id_value.clone()], |row| {
            let mut vals = Vec::with_capacity(n);
            for i in 0..n {
                vals.push(row.get::<_, Value>(i)?);
            }
            Ok(vals)
        })
        .ok();

    let Some(current) = current else {
        println!("Запис не знайдено");
        return Ok(());
    };

    let mut set_clauses = Vec::new();
    let mut set_values: Vec<Value> = Vec::new();

    for (c, old_val) in cols.iter().zip(current.iter()) {
        if c.name == pk_name {
            continue;
        }
        let input = prompt(&format!(
            "{} [{}] (Enter - залишити): ",
            c.name,
            value_to_string(old_val)
        ));
        if input.is_empty() {
            continue;
        }
        set_values.push(coerce_value(&input, &c.col_type));
        set_clauses.push(format!("{} = ?{}", quote_ident(&c.name), set_values.len()));
    }

    if set_clauses.is_empty() {
        println!("Немає змін");
        return Ok(());
    }

    set_values.push(id_value);
    let sql = format!(
        "UPDATE {} SET {} WHERE {} = ?{}",
        quote_ident(table),
        set_clauses.join(", "),
        quote_ident(&pk_name),
        set_values.len()
    );
    conn.execute(&sql, params_from_iter(set_values))?;
    println!("Оновлено!");
    Ok(())
}

fn delete_record(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    let pk_col = find_pk_col(&cols);
    let pk_name = pk_col.map(|c| c.name.clone()).unwrap_or_else(|| "rowid".to_string());
    let pk_type = pk_col.map(|c| c.col_type.clone()).unwrap_or_else(|| "INTEGER".to_string());

    let id_input = prompt(&format!("{} запису для видалення: ", pk_name));
    if id_input.is_empty() {
        return Ok(());
    }
    let confirm = prompt(&format!("Видалити запис {}={}? (y/N): ", pk_name, id_input));
    if confirm.trim().to_lowercase() != "y" {
        println!("Скасовано");
        return Ok(());
    }

    let id_value = coerce_value(&id_input, &pk_type);
    let sql = format!(
        "DELETE FROM {} WHERE {} = ?1",
        quote_ident(table),
        quote_ident(&pk_name)
    );
    let affected = conn.execute(&sql, params![id_value])?;
    if affected > 0 {
        println!("Видалено!");
    } else {
        println!("Запис не знайдено");
    }
    Ok(())
}

// ---------- Експорт у CSV ----------

fn export_csv(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    let col_names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
    let select_cols = col_names
        .iter()
        .map(|c| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!("SELECT {} FROM {}", select_cols, quote_ident(table));
    let mut stmt = conn.prepare(&sql)?;
    let n = col_names.len();

    let rows = stmt.query_map([], |row| {
        let mut vals = Vec::with_capacity(n);
        for i in 0..n {
            let v: Value = row.get(i)?;
            vals.push(value_to_string(&v));
        }
        Ok(vals)
    })?;

    let default_name = format!("{}.csv", table);
    let file_in = prompt(&format!("Ім'я CSV-файлу [{}]: ", default_name));
    let file_name = if file_in.is_empty() { default_name } else { file_in };

    if Path::new(&file_name).is_dir() {
        println!("Помилка: '{}' - це директорія", file_name);
        return Ok(());
    }

    let mut out = String::new();
    out.push_str(&col_names.iter().map(|c| csv_escape(c)).collect::<Vec<_>>().join(","));
    out.push_str("\r\n");

    let mut count = 0;
    for r in rows {
        let vals = r?;
        out.push_str(&vals.iter().map(|v| csv_escape(v)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
        count += 1;
    }

    match std::fs::write(&file_name, out) {
        Ok(_) => println!("Експортовано {} записів у '{}'", count, file_name),
        Err(e) => println!("Помилка запису файлу: {}", e),
    }
    Ok(())
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

// ---------- Імпорт з CSV ----------

fn parse_csv(content: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }

    // ігнор порожніх рядків
    rows.retain(|r| !(r.len() == 1 && r[0].is_empty()));
    rows
}

fn import_csv(conn: &Connection, table: &str) -> Result<()> {
    let cols = get_columns(conn, table)?;
    if cols.is_empty() {
        println!("У таблиці немає стовпців");
        return Ok(());
    }

    let default_name = format!("{}.csv", table);
    let file_in = prompt(&format!("Ім'я CSV-файлу для імпорту [{}]: ", default_name));
    let file_name = if file_in.is_empty() { default_name } else { file_in };

    let content = match std::fs::read_to_string(&file_name) {
        Ok(c) => c,
        Err(e) => {
            println!("Помилка читання файлу '{}': {}", file_name, e);
            return Ok(());
        }
    };

    let mut rows = parse_csv(&content);
    if rows.is_empty() {
        println!("Файл порожній");
        return Ok(());
    }
    let header = rows.remove(0);

    // зіставлення заголовка CSV зі стовпцями таблиці (без урахування регістру)
    let col_by_name: std::collections::HashMap<String, &ColumnInfo> = cols
        .iter()
        .map(|c| (c.name.to_lowercase(), c))
        .collect();

    let mut matched: Vec<(usize, &ColumnInfo)> = Vec::new();
    let mut unmatched: Vec<String> = Vec::new();
    for (i, h) in header.iter().enumerate() {
        let key = h.trim().to_lowercase();
        match col_by_name.get(&key) {
            Some(c) => matched.push((i, c)),
            None => unmatched.push(h.clone()),
        }
    }

    if matched.is_empty() {
        println!(
            "Жоден заголовок CSV не збігся зі стовпцями таблиці '{}'",
            table
        );
        println!(
            "Стовпці таблиці: {}",
            cols.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", ")
        );
        println!("Заголовки CSV: {}", header.join(", "));
        return Ok(());
    }

    println!(
        "Зіставлені стовпці: {}",
        matched.iter().map(|(_, c)| c.name.clone()).collect::<Vec<_>>().join(", ")
    );
    if !unmatched.is_empty() {
        println!("Без збігу (будуть проігноровані): {}", unmatched.join(", "));
    }

    let confirm = prompt(&format!(
        "Імпортувати {} рядків у таблицю '{}'? (y/N): ",
        rows.len(),
        table
    ));
    if confirm.trim().to_lowercase() != "y" {
        println!("Скасовано");
        return Ok(());
    }

    let names: Vec<String> = matched.iter().map(|(_, c)| quote_ident(&c.name)).collect();
    let placeholders: Vec<String> = (1..=names.len()).map(|i| format!("?{}", i)).collect();
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({})",
        quote_ident(table),
        names.join(", "),
        placeholders.join(", ")
    );

    let mut inserted = 0;
    let mut errors = 0;
    for row in &rows {
        if row.iter().all(|f| f.is_empty()) {
            continue;
        }
        let mut values: Vec<Value> = Vec::with_capacity(matched.len());
        for (csv_i, col) in &matched {
            let raw = row.get(*csv_i).map(|s| s.as_str()).unwrap_or("");
            if raw.is_empty() {
                values.push(Value::Null);
            } else {
                values.push(coerce_value(raw, &col.col_type));
            }
        }
        match conn.execute(&sql, params_from_iter(values)) {
            Ok(_) => inserted += 1,
            Err(e) => {
                errors += 1;
                if errors <= 5 {
                    println!("Помилка вставки рядка: {}", e);
                }
            }
        }
    }

    println!("Імпортовано записів: {}. Помилок: {}", inserted, errors);
    Ok(())
}

// ---------- Довільний SQL ----------

fn run_sql(conn: &Connection) -> Result<()> {
    let sql = prompt("SQL> ");
    if sql.is_empty() {
        return Ok(());
    }

    let trimmed = sql.trim().to_uppercase();
    if trimmed.starts_with("SELECT") || trimmed.starts_with("PRAGMA") {
        match conn.prepare(&sql) {
            Ok(mut stmt) => {
                let col_names: Vec<String> =
                    stmt.column_names().iter().map(|s| s.to_string()).collect();
                let n = col_names.len();
                match stmt.query_map([], |row| {
                    let mut vals = Vec::with_capacity(n);
                    for i in 0..n {
                        let v: Value = row.get(i)?;
                        vals.push(value_to_string(&v));
                    }
                    Ok(vals)
                }) {
                    Ok(rows) => {
                        print_row(&col_names);
                        println!("{:-<80}", "");
                        let mut count = 0;
                        for r in rows {
                            match r {
                                Ok(vals) => {
                                    print_row(&vals);
                                    count += 1;
                                }
                                Err(e) => println!("Помилка рядка: {}", e),
                            }
                        }
                        println!("\nРядків: {}", count);
                    }
                    Err(e) => println!("Помилка: {}", e),
                }
            }
            Err(e) => println!("Помилка: {}", e),
        }
    } else {
        match conn.execute(&sql, []) {
            Ok(n) => println!("OK, зачеплено рядків: {}", n),
            Err(e) => println!("Помилка: {}", e),
        }
    }
    Ok(())
}

// ---------- Утиліти ----------

fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn coerce_value(input: &str, col_type: &str) -> Value {
    let t = col_type.to_uppercase();
    if t.contains("INT") {
        if let Ok(n) = input.parse::<i64>() {
            return Value::Integer(n);
        }
    }
    if t.contains("REAL") || t.contains("FLOA") || t.contains("DOUB") || t.contains("NUM") {
        if let Ok(f) = input.parse::<f64>() {
            return Value::Real(f);
        }
    }
    Value::Text(input.to_string())
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::Null => "NULL".to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(b) => format!("<blob {} байт>", b.len()),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let t: String = s.chars().take(max).collect();
        format!("{}…", t)
    } else {
        s.to_string()
    }
}

fn print_row(vals: &[String]) {
    let cells: Vec<String> = vals.iter().map(|v| truncate(v, 20)).collect();
    println!(
        "{}",
        cells
            .iter()
            .map(|c| format!("{:<20}", c))
            .collect::<Vec<_>>()
            .join(" | ")
    );
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    io::stdout().flush().unwrap();
    let mut input = String::new();
    io::stdin().read_line(&mut input).unwrap();
    input.trim().to_string()
}