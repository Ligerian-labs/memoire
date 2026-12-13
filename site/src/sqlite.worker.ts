import initSqlJs, { type Database, type SqlValue } from "sql.js";
import wasmUrl from "sql.js/dist/sql-wasm-browser.wasm?url";

export type Request = { action: "create" | "download" } | { action: "query"; sql: string };
export type Reply = { error: string } | { file: Uint8Array } | { columns: string[]; rows: string[][]; message: string };

let db: Database;

function format(value: SqlValue): string {
  if (value === null) return "NULL";
  if (value instanceof Uint8Array) return `[${value.length} bytes]`;
  const text = String(value);
  return text.length > 200 ? text.slice(0, 200) + "…" : text;
}

// Fetch a bounded preview, even for a query with no LIMIT. Show the final
// statement's result so an INSERT followed by a SELECT works in one click.
function run(sql: string): Reply {
  let result: Reply = { error: "Enter a SQL statement." };
  for (const statement of db.iterateStatements(sql)) {
    const columns = statement.getColumnNames();
    if (columns.length > 32) throw new Error("Select up to 32 columns for the preview.");
    const rows: string[][] = [];
    let more = false;
    while (statement.step()) {
      if (rows.length === 50) {
        more = true;
        break;
      }
      rows.push(statement.get().map(format));
    }
    const message = !columns.length
      ? "Statement executed."
      : more
        ? "Showing the first 50 rows."
        : `${rows.length} row${rows.length === 1 ? "" : "s"} returned.`;
    result = { columns, rows, message };
  }
  return result;
}

async function execute(request: Request): Promise<Reply> {
  if (request.action === "create") {
    const sqlite = await initSqlJs({ locateFile: () => wasmUrl });
    db = new sqlite.Database();
    db.run(`
      CREATE TABLE agents (id INTEGER PRIMARY KEY, name TEXT, tasks INTEGER);
      INSERT INTO agents (name, tasks) VALUES ('Scout', 12), ('Atlas', 28), ('Echo', 6);
    `);
    return { columns: [], rows: [], message: "Created the agents table with 3 rows. Run the query to see them." };
  }
  if (request.action === "query") return run(request.sql);
  return { file: db.export() };
}

self.onmessage = async ({ data }: MessageEvent<Request>) => {
  try {
    self.postMessage(await execute(data));
  } catch (error) {
    self.postMessage({ error: error instanceof Error ? error.message : "Could not run that statement." });
  }
};
