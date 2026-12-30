// The "Task Manager" tab of a session: the simple and the advanced view. The graphs of the monitor are the page
// "Performance" of both; they are built once and kept, so they go on while another page is looked at.
import { h } from './dom';
import { t } from './i18n';
import { MonitorSource } from './monitor';
import { MonitorDetail } from './taskmgr';
import { TaskSource } from './tasks';
import { Mode, TaskView } from './taskview';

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
  private modes = h('span', { class: 'tk-seg' });

  constructor(
    private monitor: MonitorSource,
    o: MonitorPaneOptions,
  ) {
    // "Processes" in the list of "Performance" goes to the list of processes
    this.detail = new MonitorDetail(monitor, () => this.tasks.go('list'));
    this.source = new TaskSource(monitor, o.session, () => this.tasks.listing());
    this.tasks = new TaskView(this.source, { performance: this.detail.el, place: monitor.target, openFolder: o.openFolder });
    this.el = h('div', { class: 'mp', tabindex: '-1' }, h('div', { class: 'mp-head' }, this.modes), h('div', { class: 'mp-stage' }, h('div', { class: 'mp-view' }, this.tasks.el)));
    this.el.addEventListener('keydown', (e) => {
      if (!e.ctrlKey || e.code !== 'KeyE') return;
      e.preventDefault();
      this.setMode(this.tasks.mode === 'simple' ? 'advanced' : 'simple');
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

  /** The graphs: what a click on those under the terminal opens. */
  performance(): void {
    this.tasks.go('perf');
    this.el.focus();
  }

  /** The list with this process selected. */
  reveal(pid: number, start: string): void {
    this.tasks.show(pid, start);
    this.el.focus();
  }

  private setMode(mode: Mode): void {
    this.tasks.setMode(mode);
    this.paint();
    // the focus was in a part that may be rebuilt
    this.el.focus();
  }

  private paint(): void {
    const hint = t('Simple and advanced view (Ctrl+E)');
    const button = (mode: Mode, label: string) => h('button', { type: 'button', class: this.tasks.mode === mode ? 'on' : '', 'data-testid': `mp-${mode}`, 'aria-pressed': String(this.tasks.mode === mode), title: hint, onclick: () => this.setMode(mode) }, label);
    this.modes.replaceChildren(button('simple', t('Simple')), button('advanced', t('Advanced')));
  }
}
