import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { Grid } from './grid';

describe('Interactive results', () => {
  it('searches beyond previews, resets filters on replacement and preserves original row numbers', async () => {
    TestBed.configureTestingModule({ providers: [provideRouter([])] });
    const fixture = TestBed.createComponent(Grid);
    fixture.componentRef.setInput('columns', [{ name: 'body', decltype: 'TEXT' }]);
    fixture.componentRef.setInput('rows', [['first'], ['x'.repeat(250) + 'tail']]);
    fixture.componentRef.setInput('offset', 100);
    fixture.detectChanges();
    const host: HTMLElement = fixture.nativeElement;
    const search = host.querySelector<HTMLInputElement>('input[type=search]');
    expect(search).not.toBeNull();
    search!.value = 'TAIL';
    search!.dispatchEvent(new Event('input'));
    await fixture.whenStable();
    expect(host.querySelectorAll('tbody tr')).toHaveLength(1);
    expect(host.querySelector('tbody .rownum')?.textContent?.trim()).toBe('102');
    fixture.componentRef.setInput('rows', [['new']]);
    fixture.detectChanges();
    expect(host.querySelector('tbody')?.textContent).toContain('new');
  });
});
