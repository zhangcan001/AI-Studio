// @vitest-environment node
import { describe, it, expect } from "vitest";
import { backendBoundary, productionRust, sqlFootprint } from "../../scripts/backend-boundary-guard.mjs";

describe("Backend direct-SQL boundary", () => {
  it("prevents production SQL/sqlx growth in commands and application while recognizing real test scopes", () => {
    expect(backendBoundary(".").violations).toEqual([]);
    const fixture = '// sqlx::query("SELECT x FROM x")\n#[cfg(test)] mod tests {fn f(){sqlx::query("SELECT y FROM y");}}\nfn real(){ sqlx :: query("SELECT z FROM z"); }';
    expect(sqlFootprint(fixture)).toEqual({ sqlx: 1, pools: 0, sql: 1 });
    expect(sqlFootprint("use sqlx::{SqlitePool as Renamed};")).toMatchObject({ sqlx: 1, pools: 1 });
    expect(sqlFootprint('fn real(){let q = r###"PRAGMA foreign_keys"###;}')).toMatchObject({ sql: 1 });
    expect(sqlFootprint("/* outer /* sqlx:: */ nested */ fn clean() {}")).toEqual({ sqlx: 0, pools: 0, sql: 0 });
    expect(productionRust('#[cfg(test)] fn test(){let x="}";} fn live(){sqlx::query("SELECT x FROM x");}')).toContain("fn live()");
    expect(sqlFootprint('#[cfg(not(test))] fn real(){sqlx::query("SELECT x FROM x");}').sqlx).toBe(1);
  });
});
