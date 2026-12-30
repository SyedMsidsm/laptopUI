// The moving backgrounds. Each one is a small program for the graphics card, compiled by build.rs when Quanta is built.
// S: the size in pixels, T: seconds, H: the hour of the day. The drawings are Quanta's own.
cbuffer Now : register(b0) { float2 S; float T, H; };
float4 whole(uint i : SV_VertexID) : SV_Position { return float4(i == 2 ? 3 : -1, i == 1 ? 3 : -1, 0, 1); }
float h1(float2 p){ p = frac(p * float2(123.34, 456.21)); p += dot(p, p + 45.32); return frac(p.x * p.y); }
float2 h2(float2 p){ float n = h1(p); return float2(n, h1(p + n + 7.7)); }
float ns(float2 p){ float2 i = floor(p), f = frac(p); f = f * f * (3.0 - 2.0 * f); return lerp(lerp(h1(i), h1(i + float2(1, 0)), f.x), lerp(h1(i + float2(0, 1)), h1(i + float2(1, 1)), f.x), f.y); }
float fbm(float2 p){ float a = 0.5, s = 0.0; [loop] for (int i = 0; i < 6; i++) { s += a * ns(p); p = mul(p, float2x2(1.6, 1.2, -1.2, 1.6)) + 3.1; a *= 0.5; } return s; }
// Stars: a few in each cell, mostly faint, some of them warm or cool.
float3 stars(float2 p, float d){ float3 c = (float3)0; [loop] for (int k = 0; k < 3; k++) { float z = d * (1.0 + float(k) * 0.9); float2 q = p * z, i = floor(q), f = frac(q) - 0.5, r = h2(i + float(k) * 19.0); float b = pow(h1(i + 3.3 + float(k)), 26.0), l = length(f - (r - 0.5) * 0.7) / z * max(S.y, 420.0); c += b * exp(-l * l * lerp(2.2, 0.75, b)) * lerp(float3(0.8, 0.88, 1.0), float3(1.0, 0.9, 0.78), r.y) * 0.95; } return c; }
float3 film(float3 c, float2 at){ c = max(c, 0.0); c = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14); c = pow(c, (float3)(1.0 / 2.2)); return c + (h1(at.xy + frac(T)) - 0.5) / 255.0; }

// The sun touches the edge of the planet at six in the morning and in the evening.
float4 planet(float4 pos : SV_Position) : SV_Target { float2 at = float2(pos.x, S.y - pos.y); float2 p = (at.xy - 0.5 * S) / S.y; float2 o = float2(0.06, -1.02); float R = 1.12; float2 q = p - o; float d = length(q);
float a = (H - 6.0) / 24.0 * 6.28318; float3 L = normalize(float3(-0.22 * cos(a) - 0.12, 0.52 + 0.42 * abs(sin(a)), sin(a) * 1.6 - 1.02)); float day = smoothstep(-0.25, 0.5, sin(a));
float3 c = stars(p + float2(T * 0.0008, 0.0), 17.0) * (d > R ? 1.0 : 0.0);
float2 u = normalize(q), l2 = normalize(L.xy); float lit = pow(max(dot(u, l2) * 0.5 + 0.5, 0.0), 5.0);
float3 air = lerp(float3(0.75, 0.5, 0.32), float3(0.3, 0.55, 0.8), smoothstep(-0.1, 0.35, L.z));
if (d < R) { float3 n = float3(q, sqrt(R * R - d * d)) / R; float s = dot(n, L); float2 m = float2(n.x + T * 0.0035, n.y * 1.25) / (n.z * 0.35 + 0.8);
float land = smoothstep(0.5, 0.58, fbm(m * 2.6 + 4.0)), cl = smoothstep(0.42, 0.82, fbm(m * float2(3.2, 4.6) + float2(T * 0.004, fbm(m * 3.0) * 1.4)));
float3 g = lerp(float3(0.012, 0.045, 0.085), float3(0.075, 0.085, 0.07) * (0.6 + fbm(m * 9.0)), land); g = lerp(g, float3(0.5, 0.55, 0.6), cl * 0.85);
float t = smoothstep(-0.06, 0.32, s); float3 warm = lerp(float3(1.0, 0.5, 0.25), (float3)1.0, smoothstep(0.0, 0.4, s)); c = g * t * warm * 0.85;
float city = pow(ns(m * 90.0), 12.0) * smoothstep(0.45, 0.7, fbm(m * 7.0 + 9.0)) * land * (1.0 - cl) * (1.0 - smoothstep(-0.18, 0.02, s)); c += float3(1.0, 0.72, 0.4) * city * 2.6;
float e = pow(1.0 - n.z, 3.2); c += air * e * smoothstep(-0.3, 0.45, s) * 0.8; c += float3(0.004, 0.007, 0.011); }
else { float e = exp(-(d - R) * 42.0), w = exp(-(d - R) * 9.0); c += air * (e * 1.15 + w * 0.05) * (lit * (1.0 - day * 0.3) + day * 0.35); }
float2 sun = o + l2 * (R + 0.012 + max(sin(a), 0.0) * 1.1); float up = smoothstep(-0.12, 0.03, sin(a) + 0.06) * (1.0 - smoothstep(0.1, 0.6, sin(a))); float r = length((p - sun) * float2(1.0, 1.0));
c += up * (float3(1.0, 0.9, 0.75) * exp(-r * r * 2600.0) * 5.0 + float3(1.0, 0.72, 0.45) * (0.010 / (r + 0.02)) * 0.30 * exp(-r * 2.6) + float3(1.0, 0.8, 0.6) * exp(-abs(dot(p - sun, l2)) * 110.0) * exp(-abs(dot(p - sun, float2(-l2.y, l2.x))) * 11.0) * 0.5);
return float4(film(c, at), 1.0); }

// Light is bent on its way past the hole, so the far side of the disc shows above it.
float4 hole(float4 pos : SV_Position) : SV_Target { float2 at = float2(pos.x, S.y - pos.y); float2 p = (at.xy - 0.5 * S) / S.y - float2(-0.15, -0.05); float t = -0.24; p = mul(p, float2x2(cos(t), sin(t), -sin(t), cos(t)));
float3 q = float3(0.0, 1.35, -15.0), v = normalize(float3(p * 1.02, 1.0)); float cb = cos(0.09), sb = sin(0.09); v.yz = mul(v.yz, float2x2(cb, sb, -sb, cb)); float3 x = cross(q, v); float hh = dot(x, x), a = 1.0; float3 c = (float3)0; bool in_ = false;
float warm = 0.5 + 0.5 * cos((H - 20.0) / 24.0 * 6.28318);
[loop] for (int i = 0; i < 150; i++) { float r = length(q); if (r < 1.02) { in_ = true; break; } if (r > 26.0) break; float s = clamp(r * 0.11, 0.035, 0.9); float3 w = q; v += -1.5 * hh * q / pow(r, 5.0) * s; q += v * s;
if (w.y * q.y < 0.0) { float3 k = lerp(w, q, w.y / (w.y - q.y)); float R = length(k.xz); if (R > 2.5 && R < 9.5) { float g = atan2(k.z, k.x), sp = 2.2 / pow(R, 1.5); float n = 0.0;
[loop] for (int j = 0; j < 2; j++) { float ph = frac(T * 0.02 + float(j) * 0.5), th = g + (ph - 0.5) * 50.0 * sp; n += (1.0 - abs(ph * 2.0 - 1.0)) * fbm(float2(R * 3.4 + float(j) * 7.0, 0.0) + float2(cos(th), sin(th)) * R * 0.42); }
float e = smoothstep(2.5, 3.1, R) * (1.0 - smoothstep(4.5, 9.5, R)), dp = 1.0 + 0.62 * dot(normalize(float3(-k.z, 0.0, k.x)), normalize(v)) * sqrt(2.6 / R); float b = e * pow(n * 1.5, 2.2) * pow(max(dp, 0.0), 3.0) * 5.2 / R;
float3 col = lerp(float3(1.0, 0.36 + 0.06 * warm, 0.12), float3(1.0, 0.86, 0.68), smoothstep(8.0, 2.7, R)); c += a * col * b * 1.15; a *= 1.0 - clamp(e * n * 0.95, 0.0, 0.93); } } }
if (!in_) c += a * stars(v.xy / (abs(v.z) + 0.4) * 0.8 + float2(T * 0.0008, 0.0), 24.0) * 0.55;
return float4(film(c, at), 1.0); }

// More of them fall late at night.
float4 meteors(float4 pos : SV_Position) : SV_Target { float2 at = float2(pos.x, S.y - pos.y); float2 p = (at.xy - 0.5 * S) / S.y; float night = smoothstep(0.0, 0.55, cos((H - 1.0) / 24.0 * 6.28318) + 0.35); float2 m = mul((p + float2(T * 0.0008, 0.02)), float2x2(0.82, 0.57, -0.57, 0.82));
float band = exp(-m.y * m.y * 9.6), dust = fbm(m * float2(3.2, 6.0) + 2.0), y = p.y + 0.5; float3 c = stars(p + float2(T * 0.0008, 0.0), 16.0) * (1.0 + band * 0.9) * (0.35 + 0.65 * night);
c += band * (0.35 + 0.65 * night) * (float3(0.024, 0.029, 0.036) * smoothstep(0.2, 0.75, fbm(m * 4.0)) + stars(m + 5.0, 42.0) * 0.5) * (1.0 - 0.85 * smoothstep(0.45, 0.7, dust));
c += float3(0.007, 0.036, 0.019) * exp(-(y - 0.2) * (y - 0.2) * 24.0) * (0.65 + 0.6 * fbm(float2(p.x * 1.6 + T * 0.006, y * 2.0))) + lerp(float3(0.10, 0.045, 0.03), float3(0.004, 0.010, 0.012), night) * exp(-y * 5.0);
[loop] for (int i = 0; i < 4; i++) { float f = float(i), len = 6.5 + f * 2.7, n = floor(T / len + f * 0.37), k = frac(T / len + f * 0.37) * len; if (h1(float2(n, f)) > 0.35 + 0.6 * night) continue; float2 r = h2(float2(n, f + 3.0)), a = float2(-0.35 + r.x * 1.15, 0.16 + r.y * 0.32), d = normalize(float2(-0.86, -0.42 - 0.12 * r.x)); float g = k / 0.85; if (g > 1.6) continue;
float2 q = p - a - d * min(g, 1.0) * 0.42; float al = dot(q, -d), ac = abs(dot(q, float2(-d.y, d.x))), L = 0.2 * smoothstep(0.0, 0.35, g); float tail = al > 0.0 && al < L ? pow(max(1.0 - al / max(L, 0.001), 0.0), 2.0) : 0.0; c += (float3(0.85, 1.0, 0.93) * tail * exp(-ac * ac * 9e5 * (0.35 + max(al, 0.0) * 6.0)) * 1.7 + float3(0.9, 1.0, 0.95) * exp(-dot(q, q) * 9e4) * 2.5) * (1.0 - smoothstep(0.75, 1.5, g)); }
float r1 = 0.115 + 0.075 * fbm(float2(p.x * 1.7 + 3.0, 1.0)) + 0.018 * fbm(float2(p.x * 9.0, 4.0)), r2 = 0.035 + 0.10 * fbm(float2(p.x * 1.2 + 11.0, 8.0)) + 0.02 * fbm(float2(p.x * 14.0, 2.0)); c = lerp(c, float3(0.0035, 0.009, 0.008), smoothstep(-0.0015, 0.0015, r1 - y)); c = lerp(c, float3(0.0012, 0.0022, 0.0022), smoothstep(-0.0015, 0.0015, r2 - y));
return float4(film(c, at), 1.0); }

// Gas in front of far stars. It turns so slowly that you never see it move.
float4 nebula(float4 pos : SV_Position) : SV_Target { float2 at = float2(pos.x, S.y - pos.y); float2 p = (at.xy - 0.5 * S) / S.y; float2 c0 = float2(-0.18, -0.02), q = (p - c0) * 1.35 + float2(3.4 + T * 0.0010, 7.9); float eve = 0.5 + 0.5 * cos((H - 21.0) / 24.0 * 6.28318);
float2 w = float2(fbm(q * 1.2 + T * 0.003), fbm(q * 1.2 + float2(5.2, 1.3) - T * 0.002)); float2 z = float2(fbm(q + 2.6 * w + float2(1.7, 9.2)), fbm(q + 2.6 * w + float2(8.3, 2.8))); float f = fbm(q * 1.3 + 2.8 * z), r = length((p - c0) * float2(0.8, 1.15));
float body = exp(-r * r * 4.6), hollow = smoothstep(0.02, 0.30, r + (f - 0.5) * 0.35), gas = smoothstep(0.30, 0.82, f + body * 0.22) * body, edge = pow(1.0 - abs(2.0 * fbm(q * 2.3 + 3.0 * z) - 1.0), 5.0), lane = smoothstep(0.47, 0.70, fbm(q * 2.6 + z * 2.4 + 7.0));
float3 g = lerp(float3(0.010, 0.075, 0.066), float3(0.055, 0.235, 0.150), smoothstep(0.35, 0.75, f)); g = lerp(g, float3(0.34, 0.15, 0.085) * (0.7 + 0.5 * eve), smoothstep(0.40, 0.66, w.y) * smoothstep(0.16, 0.52, r) * 0.85); g += float3(0.30, 0.42, 0.35) * edge * smoothstep(0.55, 0.1, r) * 0.75;
float3 c = stars(p + float2(T * 0.0008, 0.0), 16.0) * (1.0 - gas * 0.6) + g * gas * (0.35 + 0.65 * hollow) * (1.0 - 0.88 * lane) * 1.55; float2 s = p - c0; float d = length(s);
c += float3(0.8, 1.0, 0.92) * (exp(-d * d * 60000.0) * 2.6 + 0.0007 / (d + 0.004) * exp(-d * 12.0)) + float3(0.07, 0.19, 0.14) * exp(-d * 7.5) * 0.28; float2 s2 = s - float2(0.045, -0.03); c += float3(1.0, 0.85, 0.7) * exp(-dot(s2, s2) * 160000.0) * 1.6;
return float4(film(c, at), 1.0); }
