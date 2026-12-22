import assert from 'node:assert/strict';
import test from 'node:test';
import { findMatches, replaceMatches } from '../src/lib/text-search.ts';

const found = (text: string, query: string, options = {}) => findMatches(text, query, options).map(({ start, end }) => text.slice(start, end));

test('plain, case and special characters', () => {
    assert.deepEqual(found('Hola hola HOLA', 'hola'), ['Hola', 'hola', 'HOLA']);
    assert.deepEqual(found('Hola hola', 'hola', { caseSensitive: true }), ['hola']);
    assert.deepEqual(found('1+1=2 (sí) [no]', '(sí)'), ['(sí)']);
    assert.deepEqual(found('a.b a*b', 'a.b'), ['a.b']);
    assert.deepEqual(found('ÁRBOL árbol', 'Árbol'), ['ÁRBOL', 'árbol']);
    assert.deepEqual(found('hola', '   '), []);
    assert.deepEqual(found('', 'hola'), []);
});

test('whole words respect accented letters', () => {
    assert.deepEqual(found('él y aquél', 'él', { wholeWord: true }), ['él']);
    assert.deepEqual(found('acción', 'acci', { wholeWord: true }), []);
    assert.deepEqual(found('más masa', 'mas', { wholeWord: true }), []);
    assert.deepEqual(found('¿Qué? qué', '¿Qué?', { wholeWord: true }), ['¿Qué?']);
    assert.deepEqual(found('Привет приветы', 'привет', { wholeWord: true }), ['Привет']);
    assert.deepEqual(found('snake_case snake', 'snake', { wholeWord: true }), ['snake']);
    assert.deepEqual(found('aa a a', 'a a', { wholeWord: true }), ['a a']);
    assert.deepEqual(found('東京に行く', '東京', { wholeWord: true }), ['東京']);
});

test('accents match in composed and decomposed form', () => {
    const decomposed = 'cancio\u0301n y cancio\u0301n';
    assert.equal(findMatches(decomposed, 'canción').length, 2);
    assert.equal(replaceMatches(decomposed, 'canción', 'tema').text, 'tema y tema');
    assert.equal(replaceMatches('canción', 'cancio\u0301n', 'tema').text, 'tema');
    assert.equal(replaceMatches('x cancio\u0301n fin', 'n', 'N').text, 'x caNcio\u0301N fiN');
});

test('a letter typed without its accent finds it, but not the other way round', () => {
    const ignoreAccents = true;
    assert.deepEqual(found('Los subtítulos y SUBTÍTULO', 'subtitulo', { ignoreAccents }), ['subtítulo', 'SUBTÍTULO']);
    assert.deepEqual(found('Los subtítulos', 'subtitulo'), []);
    assert.deepEqual(found('él y el', 'él', { ignoreAccents }), ['él']);
    assert.deepEqual(found('él y el', 'el', { ignoreAccents, wholeWord: true }), ['él', 'el']);
    assert.deepEqual(found('Él y el', 'El', { ignoreAccents, caseSensitive: true }), ['Él']);
    assert.deepEqual(found('un año', 'ano', { ignoreAccents }), []);
    assert.deepEqual(found('cancio\u0301n', 'cancion', { ignoreAccents }), ['cancio\u0301n']);
    assert.deepEqual(found('ещё мой мои', 'еще', { ignoreAccents }), ['ещё']);
    assert.deepEqual(found('мой мои', 'мои', { ignoreAccents }), ['мои']);
    assert.deepEqual(found('かがく', 'か', { ignoreAccents }), ['か']);
    assert.deepEqual(found('각 가', '가', { ignoreAccents }), ['가']);
    assert.deepEqual(found('a+b (sí)', '(si)', { ignoreAccents }), ['(sí)']);
});

test('the replacement is taken literally', () => {
    assert.deepEqual(replaceMatches('cuesta 5 y 5', '5', '$& $1 $$'), { text: 'cuesta $& $1 $$ y $& $1 $$', count: 2 });
    assert.deepEqual(replaceMatches('nada', 'x', 'y'), { text: 'nada', count: 0 });
    assert.equal(replaceMatches('a a a', 'a', '').text, '  ');
    assert.equal(replaceMatches('😀a😀', 'a', 'b', { wholeWord: true }).text, '😀b😀');
});
