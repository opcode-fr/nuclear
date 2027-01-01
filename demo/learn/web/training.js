// The node of a training tab (design § 4.9): the network of the π page (../web/network.js,
// links, directory, signatures), with a chain of generations instead of one reaction, and
// channels that score variants instead of running a module.
import { Learner, hash } from './nuclear_tab.js';
import { FANOUT, Network, deHex, hex, load } from './network.js';

// Positions of the held-out text scored for display; each evaluation blocks the page a moment.
const SHOWN = 2000;
const EVALUATION_MS = 5000;

export class Training extends Network {
  async prepare(id, random) {
    const [workOrder, text, heldOut, wasm] = await Promise.all(
      ['work-order.bin', 'text.bin', 'held-out.bin', 'nuclear_tab_bg.wasm'].map(load));
    this.n = new Learner(deHex(this.config.source), workOrder, id.public, this.card, text, this.channels, FANOUT, random);
    if (hex(hash(wasm)) !== hex(this.n.module_id())) throw new Error('altered compute program');
    Object.assign(this, { text, heldOut, wasm, settings: this.n.settings(), computed: 0 });
  }

  openChannel() {
    const w = new Worker('learn-channel.js', { type: 'module' });
    w.onmessage = ({ data: r }) => {
      if (r.error) return this.stop(r.error);
      this.free.push(w);
      if (!r.failed) this.computed++;
      this.event(() => (r.failed ? this.n.failed(r.tag) : this.n.done(r.tag, r.outcome, r.output, 0n)));
      this.dispatch();
    };
    w.onerror = (e) => this.stop('calculation: ' + e.message);
    w.postMessage({ wasm: this.wasm, text: this.text, settings: this.settings });
    (this.openChannels ??= []).push(w);
    this.free.push(w);
  }

  // A grain goes out with the weights of its generation; one of a generation set aside since is dropped.
  dispatch() {
    while (this.free.length && this.queue.length) {
      const t = this.queue.shift();
      const task = this.n.task(t.tag);
      if (!task.length) {
        this.event(() => this.n.failed(t.tag));
        continue;
      }
      this.free.pop().postMessage({ tag: t.tag, task, a: Number(t.a), b: Number(t.b) }, [task.buffer]);
    }
  }

  check() {
    const [, , , root, , , , , g, generations] = this.n.state();
    if (g < generations || this.finished) return;
    this.finished = true;
    if (root) this.deposit().catch(() => {});
    setTimeout(() => this.stop(null), 5000); // time for the last receipts to go around
  }

  follow() {
    const [nodes, cores, coordinators, root, children, participants, banned, refused, g, generations, reopened] = this.n.state();
    const now = Date.now();
    if (g !== this.evaluated?.g && (this.finished || !(now - this.evaluated?.t < EVALUATION_MS))) {
      this.evaluated = { g, t: now, bits: this.n.bits(this.heldOut, SHOWN), sample: this.n.sample('le capitaine ', 160, g) };
    }
    this.followed({
      nodes, cores, coordinators, root: !!root, children, participants, banned, refused, g, generations, reopened,
      branch: !!root || this.connected(), grid: this.n.grid(), finished: !!this.finished, computed: this.computed,
      weights: this.n.weights_hash(), me: this.me, bits: this.evaluated.bits, sample: this.evaluated.sample,
    });
  }
}
