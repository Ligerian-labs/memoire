import type { Database } from "sql.js";

export type Scenario = "discover" | "shared" | "solo";

export type Run = {
  scout: number[];
  shared: boolean;
  attempts: number[];
  records: number;
  requests: number;
};

// The sample API accepts up to 50 records per request. Both agents follow
// the same retry policy. Only their starting information differs.
function probe(size: number) {
  const attempts = [size];
  while (size > 50) {
    size = Math.floor(size / 2);
    attempts.push(size);
  }
  return attempts;
}

function discover(db: Database) {
  const attempts = probe(400);
  db.run("INSERT OR REPLACE INTO memory (agent, batch_size) VALUES ('Scout', ?)", [attempts.at(-1)!]);
  return attempts;
}

function transfer(db: Database, shared: boolean) {
  const first = shared ? db.exec("SELECT batch_size FROM memory WHERE agent = 'Scout'")[0]?.values[0]?.[0] : 400;
  if (typeof first !== "number" || !Number.isInteger(first) || first < 1 || first > 1000) {
    throw new Error("Run Scout again or set Scout’s batch size to a whole number from 1 to 1,000 in SQL.");
  }
  const attempts = probe(first);
  const size = attempts.at(-1)!;
  const records = 1000;
  const retries = attempts.length - 1;
  const requests = retries + Math.ceil(records / size);
  db.run("INSERT INTO runs (shared, first_batch, batch_size, retries, requests, records) VALUES (?, ?, ?, ?, ?, ?)", [
    Number(shared),
    first,
    size,
    retries,
    requests,
    records,
  ]);
  return { shared, attempts, records, requests };
}

export function simulate(db: Database, scenario: Scenario): Run {
  const scout = scenario === "discover" ? discover(db) : [];
  return { scout, ...transfer(db, scenario !== "solo") };
}
