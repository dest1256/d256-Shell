// The "Monitor" tab of a session: the monitor itself and the task manager, one of them on screen. Both are built once
// and kept, so switching is instant and graphs, selection, search and scrolling stay. Which of them was looked at
// last is remembered for every server.
import { h } from './dom';
import { t } from './i18n';
import { MonitorSource } from './monitor';
import { MonitorDetail } from './taskmgr';
import { TaskSource } from './tasks';
import { Mode, TaskView } from './taskview';
import { pref } from './util';

export interface MonitorPaneOptions {
  /** Null: this computer. */
  session: (() => string) | null;
  openFolder?: (dir: string) => void;
}

export class MonitorPane {
  readonly el: HTMLElement;
  private detail: MonitorDetail;
  private source: TaskSource;
  private tasks: TaskView;
  private view: 'monitor' | 'tasks';
  private mode: Mode;
  private views = h('span', { class: 'tk-seg' });
  private modes = h('span', { class: 'tk-seg' });
  private monitorBox: HTMLElement;
  private tasksBox: HTMLElement;
  private keyName: string;

  constructor(
    private monitor: MonitorSource,
    o: MonitorPaneOptions,
  ) {
    this.keyName = `monview:${monitor.target}`;
    const [view, mode] = (pref.get(this.keyName) ?? '').split(':');
    this.view = view === 'tasks' ? 'tasks' : 'monitor';
    this.mode = mode === 'advanced' ? 'advanced' : 'simple';
    this.detail = new MonitorDetail(monitor, () => this.show('tasks'));
    this.source = new TaskSource(monitor, o.session, () => this.view === 'tasks' && this.tasks.el.offsetParent !== null);
    this.tasks = new TaskView(this.source, { performance: () => this.show('monitor'), openFolder: o.openFolder });
    this.monitorBox = h('div', { class: 'mp-view' }, this.detail.el);
    this.tasksBox = h('div', { class: 'mp-view' }, this.tasks.el);
    this.el = h('div', { class: 'mp', tabindex: '-1' }, h('div', { class: 'mp-head' }, this.views, h('span', { class: 'tk-grow' }), this.modes), h('div', { class: 'mp-stage' }, this.monitorBox, this.tasksBox));
    this.el.addEventListener('keydown', (e) => {
      if (this.view !== 'tasks' || !e.ctrlKey || e.code !== 'KeyE') return;
      e.preventDefault();
      this.setMode(this.mode === 'simple' ? 'advanced' : 'simple');
    });
    this.paint();
  }

  /** The tab is on screen (again). */
  shown(): void {
    this.monitor.start();
    this.source.start();
    this.tasks.schedule();
  }

  dispose(): void {
    this.source.dispose();
    this.tasks.dispose();
    this.detail.dispose();
  }

  show(view: 'monitor' | 'tasks'): void {
    if (view === this.view) return;
    this.view = view;
    this.paint();
    if (view === 'tasks') {
      this.source.start();
      this.tasks.schedule();
      this.el.focus();
    } else this.monitor.restart();
  }

  /** The task manager with this process selected. */
  reveal(pid: number, start: string): void {
    this.show('tasks');
    this.tasks.show(pid, start);
  }

  private setMode(mode: Mode): void {
    this.mode = mode;
    this.paint();
    // the focus was in a part that may be rebuilt
    this.el.focus();
  }

  private paint(): void {
    pref.set(this.keyName, `${this.view}:${this.mode}`);
    const button = (testid: string, label: string, on: boolean, run: () => void, title?: string) => h('button', { type: 'button', class: on ? 'on' : '', 'data-testid': testid, 'aria-pressed': String(on), title, onclick: run }, label);
    this.views.replaceChildren(button('mp-monitor', t('Monitor'), this.view === 'monitor', () => this.show('monitor')), button('mp-tasks', t('Task Manager'), this.view === 'tasks', () => this.show('tasks')));
    const hint = t('Simple and advanced view (Ctrl+E)');
    this.modes.replaceChildren(button('mp-simple', t('Simple'), this.mode === 'simple', () => this.setMode('simple'), hint), button('mp-advanced', t('Advanced'), this.mode === 'advanced', () => this.setMode('advanced'), hint));
    this.modes.hidden = this.view !== 'tasks';
    // hidden by visibility: the other one keeps its size and its scrolling
    this.monitorBox.classList.toggle('off', this.view !== 'monitor');
    this.tasksBox.classList.toggle('off', this.view !== 'tasks');
    this.tasks.setMode(this.mode);
  }
}
