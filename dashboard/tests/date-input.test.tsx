// The console's date field (UX Phase 2): dd/mm/yyyy in Vietnamese, ISO in English, always an ISO
// value underneath, a calendar beside it, and a refusal said in words.

import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { DateInput } from "../src/components/DateInput";
import { DateRange } from "../src/components/kit";
import { setLocale } from "../src/i18n";
import { formatDate, monthWeeks, parseDate, partsOf, within } from "../src/lib/dates";

afterEach(cleanup);

describe("dates as typed and shown", () => {
  it("formats an ISO date in the pattern", () => {
    expect(formatDate("2026-03-05", "dd/mm/yyyy")).toBe("05/03/2026");
    expect(formatDate("2026-03-05", "yyyy-mm-dd")).toBe("2026-03-05");
    expect(formatDate("", "dd/mm/yyyy")).toBe("");
  });

  it("reads what was typed, and refuses a day that does not exist", () => {
    expect(parseDate("15/03/2026", "dd/mm/yyyy")).toBe("2026-03-15");
    expect(parseDate("5/3/2026", "dd/mm/yyyy")).toBe("2026-03-05");
    expect(parseDate("05.03.2026", "dd/mm/yyyy")).toBe("2026-03-05");
    expect(parseDate("31/02/2026", "dd/mm/yyyy")).toBeNull();
    expect(parseDate("03/15/2026", "dd/mm/yyyy")).toBeNull();
    expect(parseDate("2026-02-29", "yyyy-mm-dd")).toBeNull();
    expect(parseDate("2028-02-29", "yyyy-mm-dd")).toBe("2028-02-29");
    expect(partsOf("2026-13-01")).toBeNull();
  });

  it("lays a month out in Monday-first weeks", () => {
    // March 2026 starts on a Sunday: six empty cells, then the 1st.
    const weeks = monthWeeks(2026, 3);
    expect(weeks[0]).toEqual([null, null, null, null, null, null, "2026-03-01"]);
    expect(weeks.flat().filter((day) => day !== null)).toHaveLength(31);
    expect(weeks.every((week) => week.length === 7)).toBe(true);
    expect(within("2026-03-10", "2026-03-01", "2026-03-31")).toBe(true);
    expect(within("2026-04-01", undefined, "2026-03-31")).toBe(false);
  });
});

function mount(initial: string, extra: { min?: string; max?: string } = {}) {
  const [value, setValue] = createSignal(initial);
  render(() => <DateInput label="Ngày" value={value()} onChange={setValue} {...extra} />);
  return value;
}

describe("the date field", () => {
  it("shows dd/mm/yyyy in Vietnamese and keeps an ISO value", () => {
    setLocale("vi");
    const value = mount("2026-03-15");
    const field = screen.getByLabelText("Ngày") as HTMLInputElement;
    expect(field.value).toBe("15/03/2026");
    expect(field.placeholder).toBe("dd/mm/yyyy");
    fireEvent.input(field, { target: { value: "1/4/2026" } });
    fireEvent.blur(field);
    expect(value()).toBe("2026-04-01");
    expect(field.value).toBe("01/04/2026");
  });

  it("shows the ISO form in English", () => {
    setLocale("en");
    mount("2026-03-15");
    expect((screen.getByLabelText("Ngày") as HTMLInputElement).value).toBe("2026-03-15");
  });

  it("says why a typed date is refused, and keeps the value it had", () => {
    setLocale("vi");
    const value = mount("2026-03-15", { max: "2026-03-31" });
    const field = screen.getByLabelText("Ngày") as HTMLInputElement;
    fireEvent.input(field, { target: { value: "31/02/2026" } });
    fireEvent.blur(field);
    expect(value()).toBe("2026-03-15");
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(screen.getByText(/Nhập một ngày có thật theo dạng dd\/mm\/yyyy/)).toBeTruthy();
  });

  it("chooses a day on the calendar, and moves between months", () => {
    setLocale("vi");
    const value = mount("2026-03-15", { max: "2026-04-10" });
    const open = screen.getByRole("button", { name: "Mở lịch để chọn Ngày" });
    fireEvent.click(open);
    expect(open.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: "15/03/2026" }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Tháng sau" }));
    expect((screen.getByRole("button", { name: "11/04/2026" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "02/04/2026" }));
    expect(value()).toBe("2026-04-02");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("still clamps a range that is given backwards", () => {
    setLocale("vi");
    const [range, setRange] = createSignal({ from: "2026-03-10", to: "2026-03-20" });
    render(() => (
      <DateRange
        fromLabel="Từ"
        toLabel="Đến"
        from={range().from}
        to={range().to}
        onChange={(from, to) => setRange({ from, to })}
      />
    ));
    const to = screen.getByLabelText("Đến") as HTMLInputElement;
    fireEvent.input(to, { target: { value: "05/03/2026" } });
    fireEvent.blur(to);
    // A "to" before "from" carries "from" with it, as the pair always did.
    expect(range()).toEqual({ from: "2026-03-05", to: "2026-03-05" });
  });
});
