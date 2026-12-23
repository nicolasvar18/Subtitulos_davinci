import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { ENGINE_REASONS, REVIEW_CODES } from '../src/lib/asr-review.ts';
import { ERROR_CODES } from '../src/lib/error-codes.ts';

const SRC = fileURLToPath(new URL('../src', import.meta.url));
const LOCALES = readdirSync(join(SRC, 'i18n/locales')).sort();
const PLURAL = /_(zero|one|two|few|many|other)$/;

const baseOf = (key: string) => key.replace(PLURAL, '');

function flatten(value: unknown, path: string[] = []): Array<[string, string]> {
    if (typeof value === 'string') return [[path.join('.'), value]];
    assert.ok(value && typeof value === 'object' && !Array.isArray(value), `${path.join('.')} is not a text or a group`);
    return Object.entries(value).flatMap(([key, child]) => flatten(child, [...path, key]));
}

const catalogs = Object.fromEntries(
    LOCALES.map(locale => [
        locale,
        new Map(flatten(JSON.parse(readFileSync(join(SRC, 'i18n/locales', locale, 'translation.json'), 'utf8')))),
    ]),
);
const english = catalogs.en;
const englishBases = new Set([...english.keys()].map(baseOf));

/** The placeholders of a text, over all its plural forms. */
function placeholders(catalog: Map<string, string>): Map<string, string> {
    const found = new Map<string, Set<string>>();
    for (const [key, text] of catalog) {
        const names = found.get(baseOf(key)) ?? new Set<string>();
        for (const [, name] of text.matchAll(/{{\s*([^},\s]+)[^}]*}}/g)) names.add(name);
        found.set(baseOf(key), names);
    }
    return new Map([...found].map(([key, names]) => [key, [...names].sort().join(', ')]));
}

function sourceFiles(folder: string): string[] {
    return readdirSync(folder, { withFileTypes: true }).flatMap(entry => {
        const path = join(folder, entry.name);
        if (entry.isDirectory()) return entry.name === 'locales' || entry.name === 'dev' ? [] : sourceFiles(path);
        return /\.tsx?$/.test(entry.name) ? [path] : [];
    });
}

test('all eight languages are there', () => {
    assert.deepEqual(LOCALES, ['de', 'en', 'es', 'fr', 'ja', 'ko', 'ru', 'zh']);
});

for (const locale of LOCALES) {
    const catalog = catalogs[locale];

    test(`${locale} has exactly the texts of the English catalog`, () => {
        const bases = new Set([...catalog.keys()].map(baseOf));
        assert.deepEqual([...englishBases].filter(key => !bases.has(key)), [], 'missing');
        assert.deepEqual([...bases].filter(key => !englishBases.has(key)), [], 'left over');
        assert.deepEqual([...catalog].filter(([, text]) => !text.trim()).map(([key]) => key), [], 'empty');
    });

    test(`${locale} has a text for every count`, () => {
        const rules = new Intl.PluralRules(locale);
        const needed = new Set(Array.from({ length: 1001 }, (_, count) => rules.select(count)));
        const plural = new Set([...catalog.keys()].filter(key => PLURAL.test(key)).map(baseOf));
        const missing = [...plural].flatMap(key =>
            catalog.has(key) ? [] : [...needed].map(form => `${key}_${form}`).filter(form => !catalog.has(form)),
        );
        assert.deepEqual(missing, []);
    });

    test(`${locale} uses the placeholders of the English texts`, () => {
        const expected = placeholders(english);
        const wrong = [...placeholders(catalog)].filter(([key, names]) => names !== expected.get(key));
        assert.deepEqual(wrong, []);
    });

    test(`${locale} has no long dashes`, () => {
        assert.deepEqual([...catalog].filter(([, text]) => /[\u2013\u2014]/.test(text)).map(([key]) => key), []);
    });

    // The panes are narrow: a longer title is cut off and a longer description takes a third line.
    test(`${locale} keeps titles and descriptions short`, () => {
        const titles =
            /^(actionBar\.language\.choice\.\w+\.title|captions\.mode\.(label|\w+\.name)|captions\.native\.(title|keep|check)|errorDialog\.(openLogs|copyDiagnostic|copied|details)|format\.style\.(standard|youtube|social|broadcast|film|custom)|importExport\.exportFormats\.\w+\.title|models\.(auto|vad)\.(label|badge)|models\.folder\.import|models\.manage\.cancelDownload|models\.download\.(nonCommercial|total)|settings\.(licenses|remove\.button)|speakerEditor\.track\.\w+|subtitles\.captionActions\.\w+|subtitles\.play\.(start|stop)|subtitles\.review\.(filter|previous|next|markReviewed|markAll|addCaption|dismiss)|subtitles\.transcribeAgain\.(scope|onlyCaption|language|automatic|notThisLanguage|stop)|subtitles\.weakLanguage\.models|workspace\.flow\.(connect|configure|transcribe|review|insert|export)|workspace\.(undo|redo))$/;
        const descriptions =
            /^(actionBar\.language\.choice\.\w+\.description|captions\.mode\.(newTrack|\w+\.description)|format\.style\.customDescription|importExport\.exportFormats\.vtt\.description|models\.auto\.description)$/;
        const long = [...catalog].filter(
            ([key, text]) =>
                (titles.test(baseOf(key)) && text.length > 25) || (descriptions.test(baseOf(key)) && text.length > 60),
        );
        assert.deepEqual(long, []);
    });
}

test('every text the code asks for exists', () => {
    const groups = new Set([...englishBases].map(key => key.split('.')[0]));
    const missing = new Set<string>();
    for (const file of sourceFiles(SRC)) {
        const code = readFileSync(file, 'utf8');
        const asked = [...code.matchAll(/\bt\(\s*(["'])([^"'\n]+)\1/g)].map(match => match[2]);
        // Also the ones chosen first and translated later, like `ready ? "a.b" : "a.c"`.
        const quoted = [...code.matchAll(/(["'])([a-z]\w*(?:\.[\w-]+)+)\1/g)]
            .map(match => match[2])
            .filter(key => groups.has(key.split('.')[0]));
        for (const key of [...asked, ...quoted]) {
            const isGroup = [...englishBases].some(known => known.startsWith(`${key}.`));
            if (!englishBases.has(key) && !isGroup) missing.add(`${key} (${file.slice(SRC.length + 1)})`);
        }
    }
    assert.deepEqual([...missing], []);
});

test('every code of the engine and the script has its words', () => {
    const keys = [
        ...ERROR_CODES.flatMap(code => [`errors.${code}.title`, `errors.${code}.message`]),
        ...[...REVIEW_CODES, 'other'].map(code => `subtitles.review.reasons.${code}`),
        ...ENGINE_REASONS.map(reason => `subtitles.recognition.reasons.${reason}`),
        ...['wrong_size', 'wrong_hash', 'incomplete_model', 'git_lfs_pointer', 'archive', 'not_supported', 'unreadable'].map(
            reason => `models.folder.reasons.${reason}`,
        ),
        ...['title', 'message'].map(part => `subtitles.warnings.parakeet_unavailable.${part}`),
        ...['prepare.normalize', 'analyze.vad', 'analyze.diarize', 'analyze.language', 'analyze.loading', 'transcribe', 'refine', 'finish'].map(
            step => `progressSteps.${step}`,
        ),
    ];
    assert.deepEqual(keys.filter(key => !englishBases.has(key)), []);
});
