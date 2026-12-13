/* Sinh ma QR (QR Code Model 2, ECC level M) bang JavaScript thu - khong can
 * internet, khong dung CDN. Dung cho trang admin: hien link phong thi de hoc
 * sinh quet bang Zalo.
 *
 * Cach dung:  LCOJ_QR.svg("https://abc.trycloudflare.com")  -> chuoi <svg>.
 * Ho tro text toi 213 ky tu (version 10, byte mode, ECC M).
 */
(function (global) {
  'use strict';

  /* ---------- Bang capacity cho ECC level M (version 1..10) ---------- */
  // [so codeword du lieu moi block] - cac nhom (so block, so codeword du lieu)
  var BLOCKS_M = {
    1: [[1, 16]],
    2: [[1, 28]],
    3: [[1, 44]],
    4: [[2, 32]],
    5: [[2, 43]],
    6: [[4, 27]],
    7: [[4, 31]],
    8: [[2, 38], [2, 39]],
    9: [[3, 36], [2, 37]],
    10: [[4, 43], [1, 44]]
  };
  // So ec codeword moi block (level M)
  var ECC_M = { 1: 10, 2: 16, 3: 26, 4: 18, 5: 24, 6: 16, 7: 18, 8: 22, 9: 22, 10: 26 };
  // So ky tu toi da (byte mode, ECC M)
  var BYTE_CAP_M = { 1: 14, 2: 26, 3: 42, 4: 62, 5: 84, 6: 106, 7: 122, 8: 152, 9: 180, 10: 213 };
  // Toa do center cac vi tri canh (alignment) theo version
  var ALIGN = {
    2: [6, 18], 3: [6, 22], 4: [6, 26], 5: [6, 30], 6: [6, 34],
    7: [6, 22, 38], 8: [6, 24, 42], 9: [6, 26, 46], 10: [6, 28, 50]
  };

  /* ---------- GF(256), thua so truong x^8 + x^4 + x^3 + x^2 + 1 (0x11d) ---------- */
  var EXP = new Uint8Array(512), LOG = new Uint8Array(256);
  (function () {
    var x = 1;
    for (var i = 0; i < 255; i++) {
      EXP[i] = x; LOG[x] = i;
      x <<= 1;
      if (x & 0x100) x ^= 0x11d;
    }
    for (var j = 255; j < 512; j++) EXP[j] = EXP[j - 255];
  })();
  function gfMul(a, b) {
    if (a === 0 || b === 0) return 0;
    return EXP[LOG[a] + LOG[b]];
  }

  /* ---------- Reed-Solomon ---------- */
  // Bo phan thuong (generator polynomial) = tich (x - a^i), i = 0..deg-1
  function rsGenPoly(deg) {
    var p = [1];
    for (var k = 0; k < deg; k++) {
      var q = new Array(p.length + 1).fill(0);
      for (var m = 0; m < p.length; m++) {
        q[m] ^= p[m]; // * x
        q[m + 1] ^= gfMul(p[m], EXP[k]); // * a^k
      }
      p = q;
    }
    return p;
  }

  function rsEncode(data, eccLen) {
    var gen = rsGenPoly(eccLen);
    var res = new Array(eccLen).fill(0);
    for (var i = 0; i < data.length; i++) {
      var factor = data[i] ^ res[0];
      res.shift();
      res.push(0);
      if (factor !== 0) {
        for (var j = 0; j < gen.length - 1; j++) {
          res[j] ^= gfMul(gen[j + 1], factor);
        }
      }
    }
    return res;
  }

  /* ---------- Bit buffer ---------- */
  function BitBuf() { this.bits = []; }
  BitBuf.prototype.put = function (val, len) {
    for (var i = len - 1; i >= 0; i--) this.bits.push((val >> i) & 1);
  };

  /* ---------- Chon version ---------- */
  function pickVersion(len) {
    for (var v = 1; v <= 10; v++) {
      if (BYTE_CAP_M[v] >= len) return v;
    }
    return -1;
  }

  /* ---------- Tao ma tran function module (timming, finder, alignment...) ---------- */
  function functionModules(size, version) {
    var grid = []; // 0/1, -1 = chua dat
    var reserved = []; // true = module function (khong phai data)
    for (var r = 0; r < size; r++) {
      grid.push(new Int8Array(size).fill(-1));
      reserved.push(new Uint8Array(size));
    }
    function setF(r, c, v) {
      if (r < 0 || c < 0 || r >= size || c >= size) return;
      grid[r][c] = v; reserved[r][c] = 1;
    }
    // Finder 7x7 + separator
    var pos = [[0, 0], [0, size - 7], [size - 7, 0]];
    pos.forEach(function (p) {
      var pr = p[0], pc = p[1];
      for (var r = -1; r <= 7; r++) {
        for (var c = -1; c <= 7; c++) {
          var rr = pr + r, cc = pc + c;
          var inner = r >= 0 && r <= 6 && c >= 0 && c <= 6;
          var v = 0;
          if (inner) {
            var edge = r === 0 || r === 6 || c === 0 || c === 6;
            var core = r >= 2 && r <= 4 && c >= 2 && c <= 4;
            v = (edge || core) ? 1 : 0;
          }
          setF(rr, cc, v);
        }
      }
    });
    // Timing
    for (var i = 8; i < size - 8; i++) {
      setF(6, i, i % 2 === 0 ? 1 : 0);
      setF(i, 6, i % 2 === 0 ? 1 : 0);
    }
    // Alignment
    var centers = ALIGN[version];
    if (centers) {
      for (var a = 0; a < centers.length; a++) {
        for (var b = 0; b < centers.length; b++) {
          var cr = centers[a], cc2 = centers[b];
          // bo qua vi tri trung finder
          if ((cr <= 8 && cc2 <= 8) || (cr <= 8 && cc2 >= size - 9) || (cr >= size - 9 && cc2 <= 8)) continue;
          for (var dr = -2; dr <= 2; dr++) {
            for (var dc = -2; dc <= 2; dc++) {
              var edge2 = Math.max(Math.abs(dr), Math.abs(dc)) !== 1;
              setF(cr + dr, cc2 + dc, edge2 ? 1 : 0);
            }
          }
        }
      }
    }
    // Dark module
    setF(size - 8, 8, 1);
    // Reserved cho format info (quanh finder giua) + version info (v >= 7)
    for (var k = 0; k <= 8; k++) {
      if (!reserved[8][k]) setF(8, k, 0);
      if (!reserved[k][8]) setF(k, 8, 0);
    }
    for (var k2 = 0; k2 < 8; k2++) {
      if (!reserved[8][size - 1 - k2]) setF(8, size - 1 - k2, 0);
      if (!reserved[size - 1 - k2][8]) setF(size - 1 - k2, 8, 0);
    }
    if (version >= 7) {
      for (var vr = 0; vr < 6; vr++) {
        for (var vc = 0; vc < 3; vc++) {
          setF(size - 11 + vc, vr, 0);
          setF(vr, size - 11 + vc, 0);
        }
      }
    }
    return { grid: grid, reserved: reserved };
  }

  /* ---------- Dat data (zigzag) ---------- */
  function placeData(grid, reserved, bits) {
    var size = grid.length;
    var idx = 0;
    var upward = true;
    for (var col = size - 1; col > 0; col -= 2) {
      if (col === 6) col--; // bo cot timing
      for (var i = 0; i < size; i++) {
        var row = upward ? size - 1 - i : i;
        for (var dc = 0; dc < 2; dc++) {
          var c = col - dc;
          if (reserved[row][c]) continue;
          var bit = idx < bits.length ? bits[idx] : 0;
          grid[row][c] = bit;
          idx++;
        }
      }
      upward = !upward;
    }
    return idx;
  }

  /* ---------- Mask ---------- */
  function maskFn(m, r, c) {
    switch (m) {
      case 0: return (r + c) % 2 === 0;
      case 1: return r % 2 === 0;
      case 2: return c % 3 === 0;
      case 3: return (r + c) % 3 === 0;
      case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
      case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
      case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
      default: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
    }
  }

  function applyMask(grid, reserved, m) {
    var size = grid.length;
    for (var r = 0; r < size; r++) {
      for (var c = 0; c < size; c++) {
        if (!reserved[r][c] && maskFn(m, r, c)) grid[r][c] ^= 1;
      }
    }
  }

  /* ---------- Format info (ECC M = 00) + version info ---------- */
  function formatBits(mask) {
    var data = (0 << 3) | mask; // ECC M = 0b00
    var rem = data;
    for (var i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    var v = ((data << 10) | rem) ^ 0x5412;
    return v;
  }
  function versionBits(version) {
    var rem = version;
    for (var i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >> 11) * 0x1f25);
    return (version << 12) | rem;
  }

  function placeFormat(grid, mask) {
    var size = grid.length;
    var bits = formatBits(mask);
    for (var i = 0; i < 15; i++) {
      // bit14 (MSB) dat truoc o (8,0), giam dan den bit0 (LSB) o (0,8)
      var b = (bits >> (14 - i)) & 1;
      // vi tri quanh finder giua (dung chuan QR)
      if (i < 6) grid[8][i] = b;
      else if (i < 8) grid[8][i + 1] = b;
      else if (i === 8) grid[7][8] = b;
      else grid[14 - i][8] = b;
      // ban doi
      if (i < 8) grid[size - 1 - i][8] = b;
      else grid[8][size - 15 + i] = b;
    }
    grid[size - 8][8] = 1; // dark module
  }

  function placeVersion(grid, version) {
    if (version < 7) return;
    var size = grid.length;
    var bits = versionBits(version);
    for (var i = 0; i < 18; i++) {
      var b = (bits >> i) & 1;
      var r = Math.floor(i / 3);
      var c = size - 11 + (i % 3);
      grid[r][c] = b;
      grid[c][r] = b;
    }
  }

  /* ---------- Diem penalty (chon mask tot nhat) ---------- */
  function penalty(grid) {
    var size = grid.length, score = 0, r, c, run, i;
    // Rule 1: 5 module cung mau lien tiep -> 3 + (n - 5)
    for (r = 0; r < size; r++) {
      run = 1;
      for (c = 1; c < size; c++) {
        if (grid[r][c] === grid[r][c - 1]) { run++; } else { if (run >= 5) score += 3 + (run - 5); run = 1; }
      }
      if (run >= 5) score += 3 + (run - 5);
    }
    for (c = 0; c < size; c++) {
      run = 1;
      for (r = 1; r < size; r++) {
        if (grid[r][c] === grid[r - 1][c]) { run++; } else { if (run >= 5) score += 3 + (run - 5); run = 1; }
      }
      if (run >= 5) score += 3 + (run - 5);
    }
    // Rule 2: khoi 2x2 cung mau -> 3
    for (r = 0; r < size - 1; r++) {
      for (c = 0; c < size - 1; c++) {
        var v = grid[r][c];
        if (v === grid[r][c + 1] && v === grid[r + 1][c] && v === grid[r + 1][c + 1]) score += 3;
      }
    }
    // Rule 3: mau 10111010000 hoac 00001011101 -> 40
    var pat1 = [1, 0, 1, 1, 1, 0, 1, 0, 0, 0, 0];
    var pat2 = [0, 0, 0, 0, 1, 0, 1, 1, 1, 0, 1];
    function match(get, len, pat) {
      var hits = 0;
      for (var s = 0; s + pat.length <= len; s++) {
        var ok = true;
        for (var k = 0; k < pat.length; k++) if (get(s + k) !== pat[k]) { ok = false; break; }
        if (ok) hits++;
      }
      return hits;
    }
    for (r = 0; r < size; r++) {
      (function (rr) {
        var get = function (i2) { return grid[rr][i2]; };
        score += 40 * (match(get, size, pat1) + match(get, size, pat2));
      })(r);
    }
    for (c = 0; c < size; c++) {
      (function (cc) {
        var get = function (i2) { return grid[i2][cc]; };
        score += 40 * (match(get, size, pat1) + match(get, size, pat2));
      })(c);
    }
    // Rule 4: ti le module den -> 10 * floor(|percent - 50| / 5)
    var dark = 0;
    for (r = 0; r < size; r++) for (c = 0; c < size; c++) dark += grid[r][c];
    var pct = (dark * 100) / (size * size);
    score += 10 * Math.floor(Math.abs(pct - 50) / 5);
    return score;
  }

  /* ---------- Xay ma tran QR tu text ---------- */
  function buildMatrix(text) {
    var bytes = [];
    for (var i = 0; i < text.length; i++) {
      var cc = text.charCodeAt(i);
      if (cc < 128) bytes.push(cc);
      else if (cc < 2048) { bytes.push(192 | (cc >> 6), 128 | (cc & 63)); }
      else { bytes.push(224 | (cc >> 12), 128 | ((cc >> 6) & 63), 128 | (cc & 63)); }
    }
    var version = pickVersion(bytes.length);
    if (version < 0) throw new Error('QR: text qua dai (toi da 213 ky tu)');
    var groups = BLOCKS_M[version];
    var eccLen = ECC_M[version];
    var totalData = 0;
    groups.forEach(function (g) { totalData += g[0] * g[1]; });

    // --- Ma hoa du lieu ---
    var bb = new BitBuf();
    bb.put(4, 4); // byte mode
    bb.put(bytes.length, version >= 10 ? 16 : 8);
    bytes.forEach(function (b) { bb.put(b, 8); });
    var capBits = totalData * 8;
    var term = Math.min(4, capBits - bb.bits.length);
    bb.put(0, term);
    while (bb.bits.length % 8 !== 0) bb.bits.push(0);
    var dataCw = [];
    for (var b2 = 0; b2 < bb.bits.length; b2 += 8) {
      var v2 = 0;
      for (var k = 0; k < 8; k++) v2 = (v2 << 1) | bb.bits[b2 + k];
      dataCw.push(v2);
    }
    var padBytes = [0xec, 0x11], pi = 0;
    while (dataCw.length < totalData) dataCw.push(padBytes[pi++ % 2]);

    // --- Reed-Solomon theo block + noi that ---
    var blocks = [], eccBlocks = [], off = 0;
    groups.forEach(function (g) {
      for (var n = 0; n < g[0]; n++) {
        var dat = dataCw.slice(off, off + g[1]);
        off += g[1];
        blocks.push(dat);
        eccBlocks.push(rsEncode(dat, eccLen));
      }
    });
    var maxData = Math.max.apply(null, blocks.map(function (x) { return x.length; }));
    var inter = [];
    for (var i3 = 0; i3 < maxData; i3++) {
      for (var bi = 0; bi < blocks.length; bi++) {
        if (i3 < blocks[bi].length) inter.push(blocks[bi][i3]);
      }
    }
    for (var i4 = 0; i4 < eccLen; i4++) {
      for (var bj = 0; bj < eccBlocks.length; bj++) inter.push(eccBlocks[bj][i4]);
    }
    var bits = [];
    inter.forEach(function (cw) {
      for (var k2 = 7; k2 >= 0; k2--) bits.push((cw >> k2) & 1);
    });

    // --- Dat vao ma tran + chon mask ---
    var size = 4 * version + 17;
    var base = functionModules(size, version);
    var best = null, bestScore = Infinity;
    for (var m = 0; m < 8; m++) {
      var grid = base.grid.map(function (row) { return Int8Array.from(row); });
      var reserved = base.reserved;
      placeData(grid, reserved, bits);
      applyMask(grid, reserved, m);
      placeFormat(grid, m);
      placeVersion(grid, version);
      var sc = penalty(grid);
      if (sc < bestScore) { bestScore = sc; best = grid; }
    }
    return best;
  }

  /* ---------- Ve SVG ---------- */
  function svg(text, cell) {
    cell = cell || 6;
    var grid = buildMatrix(text);
    var size = grid.length;
    var quiet = 4;
    var dim = (size + quiet * 2) * cell;
    var parts = [];
    for (var r = 0; r < size; r++) {
      for (var c = 0; c < size; c++) {
        if (grid[r][c]) {
          parts.push('M' + ((c + quiet) * cell) + ' ' + ((r + quiet) * cell) +
            'h' + cell + 'v' + cell + 'h-' + cell + 'z');
        }
      }
    }
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ' + dim + ' ' + dim +
      '" width="' + dim + '" height="' + dim + '" shape-rendering="crispEdges">' +
      '<rect width="' + dim + '" height="' + dim + '" fill="#fff"/>' +
      '<path d="' + parts.join('') + '" fill="#000"/></svg>';
  }

  global.LCOJ_QR = { svg: svg, buildMatrix: buildMatrix };
})(window);
