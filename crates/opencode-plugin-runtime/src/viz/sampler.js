// The host's sampler for `ui.plot`'s `fn` series, evaluated once per VM in `viz::install`.
//
// A host node cannot call a JS callback — by the time one is built the render has finished — so
// the sampling happens here, inside the plugin VM, while `render` still runs and so still under
// Rune's per-call watchdog. Every `fn` series comes out as plain `points`, at most 512 samples,
// sampled where the curve bends: a chord between two samples that the midpoint departs from by
// more than 0.4% of the curve's height is split again, up to the cap.
//
// A sample that is not a finite number (a pole, a NaN) splits the curve into separate runs, so
// `tan` draws as its branches instead of a line through infinity.
//
// An `area` is sampled the same way and stays an `area`, so its fill survives the sampling.
return (function (ui) {
    var CAP = 512;
    var FIRST = 64;
    var PASSES = 5;
    if (typeof ui.plot !== "function") {
        return false;
    }

    function value(fn, x) {
        var y = fn(x);
        return typeof y === "number" && isFinite(y) ? y : NaN;
    }

    function span(ys) {
        var low = Infinity;
        var high = -Infinity;
        for (var i = 0; i < ys.length; i++) {
            var y = ys[i];
            if (isFinite(y)) {
                if (y < low) low = y;
                if (y > high) high = y;
            }
        }
        return high > low ? high - low : 0;
    }

    // Runs of sampled points, split where the function is not a finite number.
    function sample(fn, x0, x1) {
        var xs = [];
        var ys = [];
        for (var i = 0; i <= FIRST; i++) {
            var x = x0 + ((x1 - x0) * i) / FIRST;
            xs.push(x);
            ys.push(value(fn, x));
        }
        var tolerance = span(ys) * 0.004 || 0.004;
        var budget = CAP - (FIRST + 1);
        for (var pass = 0; pass < PASSES && budget > 0; pass++) {
            var nx = [];
            var ny = [];
            for (var j = 0; j < xs.length; j++) {
                nx.push(xs[j]);
                ny.push(ys[j]);
                if (j + 1 >= xs.length || budget <= 0) continue;
                var mid = (xs[j] + xs[j + 1]) / 2;
                var at = value(fn, mid);
                budget--;
                var chord = (ys[j] + ys[j + 1]) / 2;
                var off = isFinite(at) && isFinite(chord) ? Math.abs(at - chord) : Infinity;
                if (off > tolerance) {
                    nx.push(mid);
                    ny.push(at);
                }
            }
            xs = nx;
            ys = ny;
        }
        var runs = [];
        var run = [];
        for (var k = 0; k < xs.length; k++) {
            if (isFinite(xs[k]) && isFinite(ys[k])) {
                run.push([xs[k], ys[k]]);
            } else if (run.length) {
                runs.push(run);
                run = [];
            }
        }
        if (run.length) runs.push(run);
        return runs;
    }

    // A `fn`-carrying series, as the series its runs draw: a `fn` becomes the `points` series it
    // draws, and an `area` stays an `area` — its fill, under the line, is what it draws.
    function sampled(series, plotRange) {
        if (series == null || typeof series !== "object") return null;
        var kind = series.kind;
        if ((kind !== "fn" && kind !== "area") || typeof series.fn !== "function") return null;
        var domain = Array.isArray(series.x) ? series.x : plotRange;
        if (!Array.isArray(domain) || domain.length < 2) return null;
        var x0 = +domain[0];
        var x1 = +domain[1];
        if (!isFinite(x0) || !isFinite(x1) || x1 <= x0) return null;
        var out = [];
        var runs = sample(series.fn, x0, x1);
        for (var i = 0; i < runs.length; i++) {
            var one = {};
            for (var key in series) {
                if (key !== "fn" && key !== "x" && key !== "kind") one[key] = series[key];
            }
            one.kind = kind === "area" ? "area" : "points";
            one.points = runs[i];
            out.push(one);
        }
        return out;
    }

    var native = ui.plot;
    ui.plot = function plot(props) {
        if (props == null || typeof props !== "object" || !Array.isArray(props.series)) {
            return native(props);
        }
        var range = Array.isArray(props.x) ? props.x : null;
        var series = [];
        for (var i = 0; i < props.series.length; i++) {
            var runs = sampled(props.series[i], range);
            if (runs == null) {
                series.push(props.series[i]);
                continue;
            }
            for (var j = 0; j < runs.length; j++) series.push(runs[j]);
        }
        var next = {};
        for (var key in props) next[key] = props[key];
        next.series = series;
        return native(next);
    };
    return true;
});
