/**
 * The line of a caption each of its words is on, told by where the word stands
 * in the text. Counting the words between spaces fails where there are none,
 * as in Chinese, Japanese or Thai.
 */
export function wordLines(text: string, words: string[]): number[] {
    const visible = (value: string) => value.replace(/\s+/g, '').length;
    const lines = text.split('\n').map(visible);
    let line = 0;
    let left = lines[0];
    return words.map(word => {
        while (left <= 0 && line < lines.length - 1) left += lines[++line];
        left -= visible(word);
        return line;
    });
}
