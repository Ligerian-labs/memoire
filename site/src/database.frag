#version 300 es
precision highp float;

uniform float size;
uniform float time;
uniform float spin;
uniform float pitch;
uniform float roll;
uniform float spread;
out vec4 fragment;

// Orthographic camera. All lengths are in platter radii.
const vec3 acid = vec3(.70, 1., .16);
const vec3 ice = vec3(.90, .975, 1.);
const vec3 steel = vec3(.65, .71, .72);
const float tau = 6.2831853;
const float height = .325;
float px;
float tilt;

mat2 rotate(float a) { return mat2(cos(a), sin(a), -sin(a), cos(a)); }
float sq(float x) { return x * x; }
float soft(float x, float width) { return exp(-sq(x/width)); }
float line(float d, float halfWidth) {
  return 1. - smoothstep(max(0.,halfWidth - .55*px), halfWidth + .55*px, abs(d));
}
float hash(vec2 p) {
  vec3 v = fract(vec3(p.xyx)*vec3(.1031,.1030,.0973));
  v += dot(v,v.yzx + 33.33);
  return fract((v.x+v.y)*v.z);
}

// Vertical studio strip lights reflected by each curved wall.
float reflections(float a) {
  return .62*soft(a+1.26,.15) + .36*soft(a+1.05,.05)
    + .53*soft(a+.84,.23) + .25*soft(a+.52,.032)
    + .16*soft(a+.21,.38) + .38*soft(a-.72,.11)
    + .95*soft(a-1.11,.07) + .41*soft(a-1.27,.14);
}

// The three sloped strokes of the mark are inlaid in the lid.
float mark(vec2 p) {
  p.x -= .36*p.y;
  p.x -= clamp(round(p.x/.263),-1.,1.)*.263;
  float corner = p.x*p.y<0. ? .15 : .013;
  vec2 q = abs(p) - vec2(.104,.31) + corner;
  return length(max(q,0.)) + min(max(q.x,q.y),0.) - corner;
}

vec3 lid(vec2 p) {
  float r = length(p);
  float a = atan(p.y,p.x);
  float turn = a+spin;
  float key = soft(p.x+.62*p.y+.7,.43) + .27*soft(p.x+.62*p.y-.76,.2);
  float spec = .5+.5*cos(3.*a-.45);
  vec3 col = vec3(.042,.057,.055) + steel*(.22*key+.12*sq(r));
  col += vec3(.19,.22,.21)*soft(r-.935,.044)*spec;
  // Concentric lathe cuts and the scale at the very outside of the glass.
  col += .021*cos(870.*r)*smoothstep(.45,.9,r);
  col += steel*(.32*line(r-.955,.003)+.36*line(r-.875,.0016)+.15*line(r-.828,.001));
  float tick = abs(fract(turn*240./tau)-.5);
  float major = abs(fract(turn*30./tau)-.5);
  col += ice*(.45*line(tick,.073)*line(r-.92,.011)+.69*line(major,.018)*line(r-.91,.023));
  col += ice*(.36+.7*spec)*line(r-.986,.006) + acid*.27*line(r-.972,.004);
  col += ice*.44*soft(r-.985,.018)*spec;
  vec2 uv = rotate(spin)*p;
  float d = mark(uv);
  col += acid*(.08*soft(d,.2)+.18*soft(d,.018));
  col -= vec3(.14)*line(d-.014,.004);
  return mix(col, mix(acid,vec3(.89,1.,.61),.38+uv.y),
             1.-smoothstep(-px,px,d));
}

// Curved smoke glass with chamfered metal rims, inset grooves, vertical
// flutes and an internal reflection of the illuminated platter below.
vec3 wall(float x, float y, float index) {
  float a = asin(clamp(x,-1.,1.));
  float u = a + spin + .17*index;
  float d = min(y,height-y);
  float bevel = exp(-d*72.);
  float key = reflections(a-.09*bevel);
  float edge = pow(abs(x),14.);
  float grain = hash(vec2(floor(u*420.),index));
  float fluting = .5+.5*cos(490.*u);
  float light = .029 + .42*key*key + .14*key + .08*edge;
  light *= .82 + .15*fluting + .3*grain;
  vec3 col = steel*light + vec3(.005,.011,.006);
  col += steel*(key+.24)*(.46*bevel + .14*soft(d-.029,.009));
  col += ice * (.43+.82*key) * (line(d-.009,.003)+.55*line(d-.036,.002));
  col *= 1.-.84*line(d-.048,.0035);
  col += ice*.26*key*line(d-.051,.002);
  col += ice*.18*key*line(d-.075,.001);
  col += ice*.68*soft(1.-abs(x),.008);
  float lower = index > -.5 ? 1. : .14;
  float upper = index < .5 ? 1. : .08;
  float reflected = lower*exp(-y*15.)+upper*exp(-(height-y)*19.);
  col += acid*(.19+.44*key+.1*grain)*reflected;
  col += acid*(.13+.66*edge)*line(d-.024,.0028);
  // Fine, broken bands of data just beneath the outer casing.
  vec2 cell = vec2(u*68.,(y-.08)*72.);
  float glint = hash(floor(cell)+index);
  float dots = line(fract(cell.y)-.5,.075)*line(fract(cell.x)-.5,.17);
  float band = smoothstep(.064,.085,d);
  col += acid*band*(.07+.8*step(.91,glint))*dots*(.52+.48*cos(1.7*time+18.*glint));
  col += ice*key*grain*band*.09;
  return col;
}

// Draw the visible cap and front half of a cylinder. The camera looks
// down from the positive z axis. The other caps are lit from their cores.
void platter(inout vec4 scene, vec2 p, float index) {
  float x = p.x;
  float z = sqrt(max(0.,1.-x*x));
  float y = p.y + tilt*z + height*.5;
  vec2 cap = vec2(x,(p.y-height*.5)/tilt);
  float r = length(cap);
  float d = min(r-1., max(abs(x)-1.,abs(y-height*.5)-height*.5));
  if (d>px) return;
  vec3 side = wall(x,clamp(y,0.,height),index);
  vec3 top;
  if (index>.5) {
    top = lid(cap);
  } else {
    float depth = 1.-r;
    float rim = soft(depth-.018,.015);
    float bright = .62+.24*cos(x*5.+index)+.13*sin(42.*x);
    top = acid*(.29+bright*rim+1.32*smoothstep(.02,.14,depth));
    top += ice*(.35*line(depth-.009,.004)+.19*line(depth-.041,.004)+.46*smoothstep(.05,.20,depth));
  }
  vec3 col = mix(side,top,smoothstep(height-px,height+px,y));
  col += ice*.18*line(d+.004,.002);
  scene = mix(scene,vec4(col,1.),1.-smoothstep(-px,px,d));
}

void core(inout vec4 scene, vec2 p, float gap, float index) {
  float x = p.x;
  float radius = .904;
  float z = sqrt(max(0.,radius*radius-x*x));
  float y = p.y + tilt*z;
  float a = asin(clamp(x/radius,-1.,1.));
  float d = max(abs(x)-radius,abs(y)-gap*.5-.05);
  if (d>px) return;
  float beam = y+.28*gap;
  float bars = hash(vec2(floor((a+spin)*188.),index));
  float transmission = .42+.5*bars+.18*cos(a*125.+time);
  vec3 col = acid*(.23+transmission*.76)*exp(-max(beam,0.)*5.);
  col += acid*(.54*soft(beam,.07)+.86*soft(beam,.026));
  col += vec3(.55,.6,.87)*soft(beam,.014);
  col += vec3(.34,.38,.50)*line(beam-.04,.002);
  col += ice*.25*reflections(a);
  scene = mix(scene,vec4(col,1.),1.-smoothstep(-px,px,d));
}

void main() {
  px = 3.2/size;
  tilt = sin(pitch);
  vec2 p = (gl_FragCoord.xy-size*.5)*px;
  p.y += .024*sin(time*1.17);
  p = rotate(roll)*p;
  float offset = .57 + spread;
  vec4 scene = vec4(0.);
  platter(scene, p+vec2(0.,offset), -1.);
  core(scene, p+vec2(0.,offset*.5), offset-height,-1.);
  platter(scene, p, 0.);
  core(scene, p-vec2(0.,offset*.5), offset-height,1.);
  platter(scene, p-vec2(0.,offset), 1.);

  // Add optical bloom around the exposed luminous seams in screen space.
  float z = sqrt(max(0.,.94*.94-p.x*p.x));
  float side = max(0.,abs(p.x)-.94);
  float y = p.y+tilt*z + .28*(offset-height);
  float seam = abs(y)-offset*.5;
  float glow = .18*soft(seam,.18)*soft(side,.16) + .42*soft(seam,.055)*soft(side,.08);
  glow += .15*soft(side,.17)*soft(abs(p.y)-offset*.5,.23)*smoothstep(.82,1.,abs(p.x));
  scene.rgb += glow*acid;
  scene.a = min(1., scene.a+glow);
  scene.rgb += (hash(gl_FragCoord.xy)-.5)*.045*scene.a;
  fragment = scene;
}
