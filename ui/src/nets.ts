// Network adapters of the monitor: what the user arranged (kept per target), the page "Networks" and the menu of an
// adapter. What an adapter is, whether it is hidden by itself and whether it is counted comes from the core.
import { api } from './api';
import { h, modal, patch, popupMenu, promptDialog, type MenuItem, type Painted } from './dom';
import { t } from './i18n';
import { drawChart, fmtBits, fmtBytes, type NetFact, type Point, type Sample } from './monitor';

export const NET = '#f08a3c';

export interface NetPrefs {
  show: Record<string, boolean>;
  names: Record<string, string>;
  grouping: 'type' | 'own' | 'none';
  groups: { id: string; name: string }[];
  member: Record<string, string>;
  folded: Record<string, boolean>;
}

const fresh = (): NetPrefs => ({ show: {}, names: {}, grouping: 'type', groups: [], member: {}, folded: {} });

/** A stored value may be from another version or edited by hand: only what has the right shape is taken. */
function sanitize(raw: unknown): NetPrefs {
  const p = fresh();
  if (!raw || typeof raw !== 'object') return p;
  const r = raw as Record<string, unknown>;
  const map = <T>(v: unknown, is: (x: unknown) => x is T): Record<string, T> =>
    Object.fromEntries(Object.entries(v && typeof v === 'object' ? v : {}).filter((e): e is [string, T] => is(e[1])));
  const bool = (x: unknown): x is boolean => typeof x === 'boolean';
  const str = (x: unknown): x is string => typeof x === 'string' && x !== '';
  p.show = map(r.show, bool);
  p.names = map(r.names, str);
  p.member = map(r.member, str);
  p.folded = map(r.folded, bool);
  if (r.grouping === 'own' || r.grouping === 'none') p.grouping = r.grouping;
  if (Array.isArray(r.groups)) p.groups = r.groups.filter((g): g is { id: string; name: string } => !!g && str((g as { id?: unknown }).id) && str((g as { name?: unknown }).name));
  return p;
}

/** The arrangement of one target ("local", "server:<id>"; a quick connection is kept only while the program runs). */
export class NetStore {
  prefs = fresh();
  private subs = new Set<() => void>();
  private touched = false;

  private constructor(private target: string) {}

  private static all = new Map<string, NetStore>();

  static of(target: string): NetStore {
    let s = NetStore.all.get(target);
    if (!s) NetStore.all.set(target, (s = new NetStore(target)));
    return s;
  }

  private get kept(): boolean {
    return this.target === 'local' || this.target.startsWith('server:');
  }

  /** Read again what is stored (another copy of the program may have changed it). */
  async load(): Promise<void> {
    if (!this.kept) return;
    this.touched = false;
    try {
      const r = await api.netsGet(this.target);
      if (this.touched) return; // changed here meanwhile: that is the newer state
      this.prefs = sanitize(r.prefs);
      this.emit();
    } catch {
      // the defaults stay
    }
  }

  subscribe(fn: () => void): () => void {
    this.subs.add(fn);
    return () => this.subs.delete(fn);
  }

  private emit(): void {
    for (const f of this.subs) f();
  }

  change(fn: (p: NetPrefs) => void): void {
    fn(this.prefs);
    this.touched = true;
    this.emit();
    if (this.kept) void api.netsSet(this.target, this.prefs as unknown as Record<string, unknown>).catch(() => {});
  }

  reset(): void {
    this.prefs = fresh();
    this.touched = true;
    this.emit();
    if (this.kept) void api.netsSet(this.target, null).catch(() => {});
  }

  visible(n: NetFact): boolean {
    return this.prefs.show[n.name] ?? !n.auto_hidden;
  }

  title(name: string): string {
    return this.prefs.names[name] || name;
  }
}

/** The adapters of a sample; a source that says nothing about them: every one is an ordinary adapter. */
export function factsOf(s: Sample): NetFact[] {
  if (s.nets) return s.nets;
  return (s.ifaces ?? []).map((i) => ({ name: i.name, group: 'physical', kind: 'ethernet', state: 'up', speed_mbit: null, ips: [], mac: null, auto_hidden: false, counted: true, under: false }));
}

export const kindName = (n: NetFact): string =>
  ({ ethernet: 'Ethernet', wifi: 'Wi-Fi', switch_port: t('Switch port'), cpu_port: t('CPU port of the switch'), bridge: t('Bridge'), docker_bridge: t('Docker bridge'), veth: t('veth (container)'), vlan: 'VLAN', bond: t('Bond'), tunnel: t('Tunnel'), vpn: 'VPN', virtual: t('Virtual adapter') })[n.kind] ?? n.kind;

export const stateName = (n: NetFact): string => ({ up: t('working'), down: t('switched off'), no_cable: t('no cable'), no_link: t('not connected') })[n.state] ?? n.state;

export const linkText = (mbit: number | null | undefined): string => (!mbit ? '—' : mbit >= 1000 ? `${(mbit / 1000).toLocaleString()} ${t('Gbit/s')}` : `${mbit} ${t('Mbit/s')}`);

/** The tooltip of an adapter's name. */
export const realName = (n: NetFact): string => t('Real name: {0}', n.label ? `${n.name} (${n.label})` : n.name);

/** What the total speed is made of. */
export function countedText(s: Sample, store?: NetStore): string {
  if (!s.nets) return '';
  const names = s.nets.filter((n) => n.counted).map((n) => store?.title(n.name) ?? n.name);
  const list = names.join(', ') || '—';
  return s.net_by === 'route' ? t('Total speed: {0} (they carry the default route)', list) : t('Total speed: {0} (no default route: the physical adapters that are not in a bridge)', list);
}

// ------------------------------------------------------------------ the menu of an adapter

function renameDialog(store: NetStore, n: NetFact): void {
  void modal<string>((close) => {
    const input = h('input', { type: 'text', value: store.prefs.names[n.name] ?? '', placeholder: t('Empty: the real name'), maxlength: '80', 'data-testid': 'net-name', spellcheck: 'false', autocomplete: 'off' }) as HTMLInputElement;
    queueMicrotask(() => (input.focus(), input.select()));
    return h(
      'form',
      { role: 'dialog', 'data-testid': 'net-rename', onsubmit: (e) => (e.preventDefault(), close(input.value)) },
      h('h3', {}, t('Own name')),
      h('div', { class: 'muted' }, realName(n)),
      input,
      n.kind === 'veth' ? h('p', { class: 'x-warn', 'data-testid': 'net-veth-warn' }, t('The names of veth adapters change when a container is restarted: your name, group and visibility will not follow.')) : null,
      h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null) }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'net-name-ok' }, 'OK')),
    );
  }).then((v) => {
    if (v === null) return;
    store.change((p) => {
      if (v.trim()) p.names[n.name] = v.trim();
      else delete p.names[n.name];
    });
  });
}

async function newGroup(store: NetStore, member?: string): Promise<void> {
  const name = (await promptDialog(t('New group'), t('Group name')))?.trim();
  if (!name) return;
  store.change((p) => {
    const id = `g${Date.now()}`;
    p.groups.push({ id, name: name.slice(0, 80) });
    if (member) {
      p.member[member] = id;
      p.grouping = 'own';
    }
  });
}

export function netMenu(store: NetStore, n: NetFact, x: number, y: number): void {
  const shown = store.visible(n);
  popupMenu(x, y, [
    { label: shown ? t('Hide') : t('Show'), testid: 'net-ctx-toggle', run: () => store.change((p) => (p.show[n.name] = !shown)) },
    { label: `${t('Rename')}…`, testid: 'net-ctx-rename', run: () => renameDialog(store, n) },
    {
      label: t('To group…'),
      testid: 'net-ctx-group',
      run: () => {
        const to = (id: string | null) => () =>
          store.change((p) => {
            if (id) p.member[n.name] = id;
            else delete p.member[n.name];
            p.grouping = 'own';
          });
        const at = store.prefs.member[n.name];
        const mark = (on: boolean, s: string) => (on ? `✓ ${s}` : s);
        const items: (MenuItem | null)[] = store.prefs.groups.map((g) => ({ label: mark(at === g.id, g.name), testid: `net-ctx-to-${g.name}`, run: to(g.id) }));
        popupMenu(x, y, [...items, { label: mark(!store.prefs.groups.some((g) => g.id === at), t('Without a group')), testid: 'net-ctx-to-none', run: to(null) }, null, { label: `+ ${t('New group')}…`, testid: 'net-ctx-new-group', run: () => void newGroup(store, n.name) }]);
      },
    },
  ]);
}

// ------------------------------------------------------------------ the page "Networks"

interface Block {
  id: string;
  name: string | null;
  own?: boolean;
  nets: NetFact[];
}

function blocks(p: NetPrefs, list: NetFact[]): Block[] {
  if (p.grouping === 'none') return [{ id: '', name: null, nets: list }];
  if (p.grouping === 'type') {
    const types: [NetFact['group'], string][] = [['physical', t('Physical')], ['bridge', t('Bridges')], ['docker', 'Docker'], ['virtual', t('Virtual')], ['vpn', 'VPN']];
    return types.map(([id, name]) => ({ id: `type:${id}`, name, nets: list.filter((n) => n.group === id) })).filter((b) => b.nets.length);
  }
  const own = p.groups.map((g) => ({ id: g.id, name: g.name, own: true, nets: list.filter((n) => p.member[n.name] === g.id) }));
  return [...own, { id: 'rest', name: t('Without a group'), nets: list.filter((n) => !p.groups.some((g) => g.id === p.member[n.name])) }];
}

export interface NetsPage {
  el: HTMLElement;
  update(s: Sample, hist: Point[], points: number): void;
}

export function netsPage(store: NetStore, host: () => string, open: (name: string) => void, redraw: () => void): NetsPage {
  const el = h('div', { class: 'tm-pane x-nets', 'data-testid': 'md-nets' });
  let search = '';
  let dragged: string | null = null;
  let last: NetFact[] = [];
  const factOf = (name: string | undefined) => last.find((n) => n.name === name);
  const at = (e: Event, sel: string) => (e.target as Element).closest<HTMLElement>(sel);

  const act = (what: string, id: string) => {
    const inBlock = () => blocks(store.prefs, last).find((b) => b.id === id)?.nets ?? [];
    if (what === 'fold') store.change((p) => (p.folded[id] = !p.folded[id]));
    else if (what === 'all' || what === 'none') store.change((p) => inBlock().forEach((n) => (p.show[n.name] = what === 'all')));
    else if (what === 'reset') {
      search = '';
      const field = el.querySelector<HTMLInputElement>('input[type=search]');
      if (field) field.value = '';
      store.reset();
    } else if (what === 'gadd') void newGroup(store);
    else if (what === 'gdel') store.change((p) => (p.groups = p.groups.filter((g) => g.id !== id)));
    else if (what === 'gren') {
      const g = store.prefs.groups.find((x) => x.id === id);
      if (g) void promptDialog(t('Rename'), t('Group name'), g.name).then((v) => v?.trim() && store.change(() => (g.name = v.trim().slice(0, 80))));
    }
  };

  el.addEventListener('click', (e) => {
    const button = at(e, 'button[data-act]');
    if (button) return act(button.dataset.act!, button.dataset.arg ?? '');
    const row = at(e, '.x-row[data-net]');
    if (!row) return;
    const box = at(e, 'input[type=checkbox]') as HTMLInputElement | null;
    if (box) store.change((p) => (p.show[row.dataset.net!] = box.checked));
    else open(row.dataset.net!);
  });
  el.addEventListener('keydown', (e) => {
    const row = e.target as HTMLElement;
    if (e.key === 'Enter' && row.matches('.x-row[data-net]')) open(row.dataset.net!);
  });
  el.addEventListener('contextmenu', (e) => {
    const n = factOf(at(e, '.x-row[data-net]')?.dataset.net);
    if (!n) return;
    e.preventDefault();
    netMenu(store, n, e.clientX, e.clientY);
  });
  el.addEventListener('change', (e) => {
    const sel = at(e, 'select[data-testid="nets-grouping"]') as HTMLSelectElement | null;
    if (sel) store.change((p) => (p.grouping = sel.value as NetPrefs['grouping']));
  });
  el.addEventListener('input', (e) => {
    const field = at(e, 'input[type=search]') as HTMLInputElement | null;
    if (!field) return;
    search = field.value;
    redraw();
  });
  // own groups: a row is dragged onto a group (its header, one of its rows or its empty place)
  el.addEventListener('dragstart', (e) => {
    dragged = at(e, '.x-row[data-net]')?.dataset.net ?? null;
    if (dragged) e.dataTransfer?.setData('text/plain', dragged);
  });
  const clearOver = () => el.querySelectorAll('.x-over').forEach((x) => x.classList.remove('x-over'));
  el.addEventListener('dragover', (e) => {
    const to = at(e, '[data-drop]')?.dataset.drop;
    if (!dragged || to === undefined) return;
    e.preventDefault();
    clearOver();
    el.querySelector(`.x-group[data-drop="${CSS.escape(to)}"]`)?.classList.add('x-over');
  });
  el.addEventListener('drop', (e) => {
    const to = at(e, '[data-drop]')?.dataset.drop;
    const name = dragged;
    dragged = null;
    clearOver();
    if (!name || to === undefined) return;
    e.preventDefault();
    store.change((p) => {
      if (to === 'rest') delete p.member[name];
      else p.member[name] = to;
    });
  });
  el.addEventListener('dragend', () => ((dragged = null), clearOver()));

  const stat = (id: string, label: string, value: string, color?: string, dashed?: boolean) =>
    h('div', { class: 'tm-stat' + (color ? ' bar' : '') + (dashed ? ' dashed' : ''), 'data-key': id, style: color ? `border-left-color:${color}` : undefined }, h('div', { class: 'tm-sl' }, label), h('div', { class: 'tm-sv', 'data-testid': `nets-stat-${id}` }, value));

  return {
    el,
    update(s, hist, points) {
      last = factsOf(s);
      const p = store.prefs;
      const rates = new Map((hist[hist.length - 1]?.ifaces ?? []).map((i) => [i.name, i]));
      const raw = new Map((s.ifaces ?? []).map((i) => [i.name, i]));
      const point = hist[hist.length - 1];
      const bits = (v: number | undefined) => (v === undefined ? '…' : fmtBits(v));
      const q = search.trim().toLowerCase();
      const list = last.filter((n) => !q || [n.name, store.title(n.name), n.label ?? '', ...n.ips].some((x) => x.toLowerCase().includes(q)));

      const spark = (name: string) => {
        const canvas = h('canvas', { class: 'x-spark', 'data-key': 'spark' }) as Painted;
        canvas.paint = function (this: Painted) {
          const of = (f: 'rx' | 'tx') => hist.map((x) => x.ifaces.find((i) => i.name === name)?.[f] ?? null);
          drawChart(this, [{ data: of('rx'), color: NET, fill: true }, { data: of('tx'), color: NET, dash: true }], { min: 125 * 1024, points });
        };
        return canvas;
      };
      const row = (n: NetFact, block: string) => {
        const r = rates.get(n.name);
        const total = raw.get(n.name);
        const shown = store.visible(n);
        const title = store.title(n.name);
        const conduit = n.kind === 'cpu_port';
        return h(
          'div',
          { class: 'x-row' + (shown ? '' : ' hid'), 'data-key': n.name, 'data-net': n.name, 'data-testid': 'nets-row', draggable: p.grouping === 'own' ? 'true' : undefined, 'data-drop': p.grouping === 'own' ? block : undefined, tabindex: '0' },
          h('input', { type: 'checkbox', checked: shown, title: t('Show in the list'), 'aria-label': `${t('Show in the list')}: ${title}` }),
          h('div', { class: 'x-name', title: realName(n) }, h('div', { class: 'x-n1' }, title), h('div', { class: 'x-n2' }, title !== n.name ? n.name : '')),
          h('div', { class: 'x-type', title: conduit ? t('The traffic of the switch ports passes through it') : undefined }, kindName(n)),
          h('span', { class: `x-state ${n.state === 'up' ? 'up' : 'off'}` }, stateName(n)),
          h('div', { class: 'x-link' }, linkText(n.speed_mbit)),
          h('div', { class: 'x-ip', title: n.ips.join('\n') || undefined }, n.ips[0] ?? '—'),
          h('div', { class: 'x-rate' }, h('div', {}, `↓ ${bits(r?.rx)}`), h('div', {}, `↑ ${bits(r?.tx)}`)),
          spark(n.name),
          h('div', { class: 'x-total' }, total ? fmtBytes(total.rx + total.tx) : '—'),
        );
      };

      const body: HTMLElement[] = [];
      for (const b of blocks(p, list)) {
        const folded = !!p.folded[b.id];
        const drop = p.grouping === 'own' ? b.id : undefined;
        if (b.name !== null) {
          // a packet once within the group too
          const sum = (f: 'rx' | 'tx') => (point ? b.nets.reduce((a, n) => a + (n.under ? 0 : (rates.get(n.name)?.[f] ?? 0)), 0) : undefined);
          const button = (what: string, text: string, cls = 'tool-sm') => h('button', { type: 'button', class: cls, 'data-act': what, 'data-arg': b.id, 'data-key': what, 'data-testid': `nets-${what}` }, text);
          body.push(
            h(
              'div',
              { class: 'x-group', 'data-key': `g:${b.id}`, 'data-drop': drop, 'data-testid': 'nets-group' },
              button('fold', folded ? '▸' : '▾', 'x-fold'),
              h('b', {}, b.name),
              h('span', { class: 'muted' }, String(b.nets.length)),
              h('span', { class: 'muted x-gsum' }, `↓ ${bits(sum('rx'))}  ↑ ${bits(sum('tx'))}`),
              h('span', { class: 'x-gbtns' }, button('all', t('Show all')), button('none', t('Hide all')), b.own ? button('gren', t('Rename')) : null, b.own ? button('gdel', t('Delete')) : null),
            ),
          );
        }
        if (folded) continue;
        for (const n of b.nets) body.push(row(n, b.id));
        if (drop !== undefined && !b.nets.length) body.push(h('div', { class: 'x-empty muted', 'data-key': `e:${b.id}`, 'data-drop': drop }, t('Drag a network here')));
      }
      if (!list.length) body.push(h('div', { class: 'muted', 'data-key': 'nothing' }, t('Nothing found')));

      const option = (v: string, text: string) => h('option', { value: v, 'data-key': v }, text);
      patch(el, [
        h('div', { class: 'tm-head', 'data-key': 'head' }, h('h2', { 'data-testid': 'md-title' }, t('Networks')), h('div', { class: 'tm-model' }, host())),
        h(
          'div',
          { class: 'x-sum', 'data-key': 'sum', title: countedText(s, store) || undefined, 'data-testid': 'nets-sum' },
          stat('rx', t('Receive'), bits(point?.rx), NET),
          stat('tx', t('Send'), bits(point?.tx), NET, true),
          stat('active', t('Active'), String(last.filter((n) => n.state === 'up').length)),
          stat('all', t('Total'), String(last.length)),
        ),
        h(
          'div',
          { class: 'x-tools', 'data-key': 'tools' },
          h('label', { 'data-key': 'gl' }, t('Grouping'), h('select', { 'data-testid': 'nets-grouping' }, option('type', t('By type')), option('own', t('My groups')), option('none', t('No groups')))),
          h('input', { type: 'search', 'data-testid': 'nets-search', placeholder: t('Search by name or IP'), 'aria-label': t('Search by name or IP') }),
          p.grouping === 'own' ? h('button', { type: 'button', class: 'tool-sm', 'data-act': 'gadd', 'data-key': 'add', 'data-testid': 'nets-add-group' }, `+ ${t('New group')}`) : null,
          h('button', { type: 'button', class: 'tool-sm', 'data-act': 'reset', 'data-key': 'reset', 'data-testid': 'nets-reset' }, t('Reset')),
        ),
        h(
          'div',
          { class: 'x-table', 'data-key': 'table' },
          h(
            'div',
            { class: 'x-row x-th', 'data-key': 'th' },
            h('span'),
            h('span', {}, t('Name')),
            h('span', { class: 'x-type' }, t('Type')),
            h('span', { class: 'x-state' }, t('State')),
            h('span', { class: 'x-link' }, t('Link')),
            h('span', { class: 'x-ip' }, t('IP address')),
            h('span', { class: 'x-rate' }, `${t('Receive')} / ${t('Send')}`),
            h('span', { class: 'x-spark' }),
            h('span', { class: 'x-total' }, t('Transferred')),
          ),
          ...body,
        ),
      ]);
      const sel = el.querySelector('select')!;
      if (sel.value !== p.grouping) sel.value = p.grouping;
      el.querySelectorAll<Painted>('canvas').forEach((c) => c.paint?.());
    },
  };
}
