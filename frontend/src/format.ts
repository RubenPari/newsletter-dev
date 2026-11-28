const relativeFormatter = new Intl.RelativeTimeFormat("it-IT", {
  numeric: "auto",
});

const DIVISIONS: Array<{ amount: number; unit: Intl.RelativeTimeFormatUnit }> =
  [
    { amount: 60, unit: "second" },
    { amount: 60, unit: "minute" },
    { amount: 24, unit: "hour" },
    { amount: 30, unit: "day" },
    { amount: 12, unit: "month" },
    { amount: Number.POSITIVE_INFINITY, unit: "year" },
  ];

export function formatRelativeDateIt(isoDate: string): string {
  const target = new Date(isoDate).getTime();
  if (Number.isNaN(target)) return "";

  let delta = (target - Date.now()) / 1000;
  if (Math.abs(delta) < 45) {
    return "pochi istanti fa";
  }

  for (const division of DIVISIONS) {
    const rounded = Math.round(delta);
    if (Math.abs(rounded) < division.amount) {
      return relativeFormatter.format(rounded, division.unit);
    }
    delta /= division.amount;
  }

  return "";
}

export function formatReadTimeIt(minutes: number | null): string | null {
  if (!minutes || minutes <= 0) return null;
  return `${minutes} min di lettura`;
}
