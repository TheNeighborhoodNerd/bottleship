// The pixel motions (#547): Melt, Downpour, Crumble, Pixelate and Dissolve.
// Columns and blocks need a graphics filter that changes every frame, which a
// stylesheet can't do. The motion's sheet names itself in --motion-pixels;
// every other motion, and anyone asking for less motion, gets nothing here.
// Each frame follows the sheet's own animation, so the sheet sets the length.
(() => {
  const SVG = 'http://www.w3.org/2000/svg';
  const make = (name, attrs, ...children) => {
    const node = document.createElementNS(SVG, name);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    node.append(...children);
    return node;
  };
  const filter = (id) => make('filter', { id, filterUnits: 'userSpaceOnUse', x: 0, y: 0, width: innerWidth, height: innerHeight, 'color-interpolation-filters': 'sRGB' });

  // How far each column has fallen at each tick, after the screen melt of
  // 1990s shooters: neighbours start a tick apart at most, speed up, then
  // fall steadily. Counted on a screen 200 lines high.
  function fall(columns) {
    const starts = [-Math.floor(Math.random() * 16)];
    for (let i = 1; i < columns; i++) {
      starts.push(Math.min(0, Math.max(-15, starts[i - 1] + Math.floor(Math.random() * 3) - 1)));
    }
    const runs = starts.map((start) => {
      const run = [];
      for (let y = start; y < 200;) {
        run.push(Math.max(0, y));
        y += y < 0 ? 1 : Math.min(y < 16 ? y + 1 : 8, 200 - y);
      }
      run.push(200);
      return run;
    });
    const ticks = Math.max(...runs.map((run) => run.length)) - 1;
    // Lines fallen by each column, part way (0 to 1) through the whole fall.
    return (part) => runs.map((run) => {
      const at = part * ticks;
      const from = Math.min(run.length - 1, Math.floor(at));
      const to = Math.min(run.length - 1, from + 1);
      return run[from] + (run[to] - run[from]) * (at - Math.floor(at));
    });
  }

  // Columns that move on their own, taken from `source`.
  function columns(node, count, source) {
    const wide = Math.ceil(innerWidth / count);
    const parts = Array.from({ length: count }, (_, i) => make('feOffset', { in: source, x: i * wide, y: 0, width: wide + 1, height: innerHeight, dy: 0, result: `c${i}` }));
    node.append(...parts, make('feMerge', {}, ...parts.map((_, i) => make('feMergeNode', { in: `c${i}` }))));
    return parts;
  }

  // Blocks `size` pixels wide, each the colour of its middle.
  const blocks = (size, result) => [
    make('feFlood', { x: Math.floor(size / 2), y: Math.floor(size / 2), width: 1, height: 1 }),
    make('feComposite', { width: size, height: size }),
    make('feTile', { result: 'grid' }),
    make('feComposite', { in: 'SourceGraphic', in2: 'grid', operator: 'in' }),
    make('feMorphology', { operator: 'dilate', radius: size / 2, result }),
  ];

  // Each motion returns what to draw part way (0 to 1) through.
  const KINDS = {
    melt(svg) {
      const node = filter('bs-motion-old');
      svg.append(node);
      const parts = columns(node, 64, 'SourceGraphic');
      const fallen = fall(parts.length);
      return (part) => fallen(part).forEach((y, i) => parts[i].setAttribute('dy', y * innerHeight / 200));
    },
    downpour(svg) {
      const node = filter('bs-motion-new');
      svg.append(node);
      const parts = columns(node, 48, 'SourceGraphic');
      const fallen = fall(parts.length);
      return (part) => fallen(part).forEach((y, i) => parts[i].setAttribute('dy', (y - 200) * innerHeight / 200));
    },
    crumble(svg) {
      const SIZE = 12;
      const node = filter('bs-motion-old');
      svg.append(node);
      node.append(...blocks(SIZE, 'blocky'));
      const parts = columns(node, Math.ceil(innerWidth / (SIZE * 3)), 'blocky');
      const fallen = fall(parts.length);
      return (part) => fallen(part).forEach((y, i) => parts[i].setAttribute('dy', Math.round(y * innerHeight / 200 / SIZE) * SIZE));
    },
    pixelate(svg) {
      const old = filter('bs-motion-old');
      const next = filter('bs-motion-new');
      svg.append(old, next);
      const SIZES = [4, 8, 12, 20, 32];
      let shown = '';
      // The old page coarsens in the first half, the new one sharpens in the second.
      return (part) => {
        const out = part < 0.5;
        const step = Math.min(SIZES.length - 1, Math.floor((out ? part : 1 - part) * 2 * SIZES.length));
        const key = `${out}${step}`;
        if (key === shown) return;
        shown = key;
        (out ? old : next).replaceChildren(...blocks(SIZES[step], 'blocky'));
      };
    },
    dissolve(svg) {
      // Squares of 8 by 8 blocks, lit four at a time in a new order each page.
      const SIZE = 24;
      const SIDE = 8;
      const node = filter('bs-motion-new');
      svg.append(node);
      const order = Array.from({ length: SIDE * SIDE }, (_, i) => i);
      for (let i = order.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [order[i], order[j]] = [order[j], order[i]];
      }
      let shown = -1;
      return (part) => {
        const step = Math.min(16, Math.floor(part * 17));
        if (step === shown) return;
        shown = step;
        if (!step) return node.replaceChildren(make('feFlood', { 'flood-opacity': 0 }));
        const lit = order.slice(0, step * 4);
        node.replaceChildren(
          ...lit.map((i) => make('feFlood', { x: (i % SIDE) * SIZE, y: Math.floor(i / SIDE) * SIZE, width: SIZE, height: SIZE, result: `b${i}` })),
          make('feMerge', { x: 0, y: 0, width: SIZE * SIDE, height: SIZE * SIDE }, ...lit.map((i) => make('feMergeNode', { in: `b${i}` }))),
          make('feTile', { result: 'lit' }),
          make('feComposite', { in: 'SourceGraphic', in2: 'lit', operator: 'in' }),
        );
      };
    },
  };

  addEventListener('pagereveal', (event) => {
    const transition = event.viewTransition;
    if (!transition) return;
    const kind = getComputedStyle(document.documentElement).getPropertyValue('--motion-pixels').trim();
    if (!Object.hasOwn(KINDS, kind)) return;
    const svg = make('svg', { width: 0, height: 0, 'aria-hidden': 'true', class: 'motion-pixels' });
    svg.style.position = 'absolute';
    document.body.append(svg);
    // Drawn now, so the first frame is already filtered.
    const draw = KINDS[kind](svg);
    draw(0);
    const done = () => svg.remove();
    transition.finished.then(done, done);
    transition.ready.then(() => {
      const clock = document.getAnimations().find((a) => a.animationName === 'px-clock');
      if (!clock) return;
      const length = clock.effect.getComputedTiming().duration;
      const frame = () => {
        if (!svg.isConnected) return;
        draw(Math.min(1, (clock.currentTime || 0) / length));
        requestAnimationFrame(frame);
      };
      frame();
    }, () => {});
  });
})();
