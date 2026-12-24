.pragma library

// Presentation data for the layouts mango reports through `mmsg get layouts`.
// The list itself always comes from the compositor; this only adds a title,
// a description and a miniature for names it knows. Geometry follows mango's
// own arrange code (src/layout/{horizontal,vertical,dwindle,scroll}.c).
//
// rects: [x, y, w, h] in screen fractions. Window 0 is the focused/master one.
// ghost rects are windows hidden behind (monocle/deck stacks). Values outside
// 0..1 are clipped, which is how the scroller strip shows off-screen windows.

function T(r) { return [r[1], r[0], r[3], r[2]]; }   // transpose for vertical_*

function vertical(base) {
    return { rects: base.rects.map(T), ghosts: (base.ghosts || []).map(T) };
}

const third = 1 / 3;

const geo = {
    tile: { rects: [[0, 0, .55, 1], [.55, 0, .45, third], [.55, third, .45, third], [.55, 2 * third, .45, third]] },
    right_tile: { rects: [[.45, 0, .55, 1], [0, 0, .45, third], [0, third, .45, third], [0, 2 * third, .45, third]] },
    center_tile: { rects: [[.225, 0, .55, 1], [.775, 0, .225, 1], [0, 0, .225, .5], [0, .5, .225, .5]] },
    dwindle: { rects: [[0, 0, .5, 1], [.5, 0, .5, .5], [.5, .5, .25, .5], [.75, .5, .25, .5]] },
    // 5 windows: row-major, the short last row centred
    grid: { rects: [[0, 0, third, .5], [third, 0, third, .5], [2 * third, 0, third, .5], [1 / 6, .5, third, .5], [.5, .5, third, .5]] },
    // 5 windows: columns, the extra windows in the right-hand columns
    fair: { rects: [[0, 0, third, 1], [third, 0, third, .5], [third, .5, third, .5], [2 * third, 0, third, .5], [2 * third, .5, third, .5]] },
    monocle: { rects: [[0, .08, 1, .92]], ghosts: [[.08, 0, .84, .92], [.04, .04, .92, .92]] },
    deck: { rects: [[0, 0, .55, 1], [.55, .08, .45, .92]], ghosts: [[.63, 0, .29, .92], [.59, .04, .37, .92]] },
    scroller: { rects: [[.1, 0, .8, 1], [-.42, 0, .52, 1], [.9, 0, .55, 1]] },
};
geo.vertical_tile = vertical(geo.tile);
geo.vertical_grid = vertical(geo.grid);
geo.vertical_fair = vertical(geo.fair);
geo.vertical_deck = vertical(geo.deck);
geo.vertical_scroller = vertical(geo.scroller);

const text = {
    tile: ["Tile", "Master on the left, the rest stacked beside it"],
    right_tile: ["Right Tile", "Master on the right, stack on the left"],
    center_tile: ["Center Tile", "Master centred, stacks on both sides"],
    vertical_tile: ["Vertical Tile", "Master on top, stack in a row below"],
    dwindle: ["Dwindle", "Each window splits the last, alternating axis"],
    grid: ["Grid", "Equal cells, filled row by row"],
    vertical_grid: ["Vertical Grid", "Equal cells, filled column by column"],
    fair: ["Fair", "Balanced columns, every window the same share"],
    vertical_fair: ["Vertical Fair", "Balanced rows, every window the same share"],
    monocle: ["Monocle", "One window fills the screen, others behind"],
    deck: ["Deck", "Master beside a single stack card"],
    vertical_deck: ["Vertical Deck", "Master above a single stack card"],
    scroller: ["Scroller", "An endless horizontal strip of columns"],
    vertical_scroller: ["Vertical Scroller", "An endless vertical strip of rows"],
};

// Grouped by family so related layouts sit together; unknown names go last.
const order = ["tile", "right_tile", "center_tile", "vertical_tile", "dwindle", "fair", "vertical_fair",
               "grid", "vertical_grid", "monocle", "deck", "vertical_deck", "scroller", "vertical_scroller"];

function sorted(layouts) {
    const rank = n => { const i = order.indexOf(n); return i < 0 ? order.length : i; };
    return layouts.slice().sort((a, b) => rank(a.name) - rank(b.name));
}

function info(name, symbol) {
    const t = text[name];
    return {
        title: t ? t[0] : name.replace(/_/g, " ").replace(/\b\w/g, c => c.toUpperCase()),
        description: t ? t[1] : "Mango layout " + symbol,
        rects: geo[name] ? geo[name].rects : [[0, 0, 1, 1]],
        ghosts: geo[name] ? (geo[name].ghosts || []) : [],
    };
}

// self-check: every known preview stays inside the strip it claims
(function () {
    for (const n in geo)
        for (const r of geo[n].rects.concat(geo[n].ghosts || []))
            if (r.length !== 4 || r[2] <= 0 || r[3] <= 0 || (n.indexOf("scroller") < 0 && (r[0] + r[2] > 1.0001 || r[1] + r[3] > 1.0001)))
                console.warn("Layouts.js: bad rect in " + n + ": " + r);
})();
