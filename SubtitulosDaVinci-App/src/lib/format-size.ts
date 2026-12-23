/** A download size as people read it, in decimal units like every download page. */
export function formatSize(bytes: number, language: string): string {
    const units = ['kilobyte', 'megabyte', 'gigabyte'] as const;
    let value = Math.max(0, bytes) / 1000;
    let unit = 0;
    while (value >= 1000 && unit < units.length - 1) {
        value /= 1000;
        unit++;
    }
    return new Intl.NumberFormat(language, {
        style: 'unit',
        unit: units[unit],
        unitDisplay: 'short',
        maximumFractionDigits: value < 10 && unit > 0 ? 1 : 0,
    }).format(value);
}
