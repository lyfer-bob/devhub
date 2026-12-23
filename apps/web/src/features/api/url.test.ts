import { describe, expect, it } from 'vitest';
import { ApiRequest } from '@devhub/shared';
import { fullUrl, splitUrl } from './url';

const req = (url: string, params: ApiRequest['params']) =>
  ApiRequest.parse({ name: 'r', method: 'GET', url, params });

describe('fullUrl', () => {
  it('appends enabled params only', () => {
    expect(
      fullUrl(
        req('{{baseUrl}}/orders', [
          { key: 'page', value: '1', enabled: true },
          { key: 'debug', value: '1', enabled: false },
          { key: 'flag', value: '', enabled: true },
        ]),
      ),
    ).toBe('{{baseUrl}}/orders?page=1&flag');
  });
  it('leaves a URL without params alone', () => {
    expect(fullUrl(req('https://x.test/a', []))).toBe('https://x.test/a');
  });
});

describe('splitUrl', () => {
  it('parses the query into params and keeps disabled ones', () => {
    const prev = [
      { key: 'page', value: '1', enabled: true, description: 'page number' },
      { key: 'debug', value: '1', enabled: false },
    ];
    expect(splitUrl('https://x.test/a?page=2&q={{term}}&flag', prev)).toEqual({
      url: 'https://x.test/a',
      params: [
        { key: 'page', value: '2', enabled: true, description: 'page number' },
        { key: 'q', value: '{{term}}', enabled: true },
        { key: 'flag', value: '', enabled: true },
        { key: 'debug', value: '1', enabled: false },
      ],
    });
  });
  it('removing the query drops enabled params', () => {
    expect(splitUrl('https://x.test/a', [{ key: 'a', value: '1', enabled: true }])).toEqual({
      url: 'https://x.test/a',
      params: [],
    });
  });
  it('round-trips with fullUrl', () => {
    const v = 'https://x.test/a?x=1&y=a%20b';
    const { url, params } = splitUrl(v, []);
    expect(fullUrl(req(url, params))).toBe(v);
  });
});
