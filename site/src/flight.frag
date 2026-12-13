#version 300 es
precision highp float;
uniform vec4 view; // screen width, height, time, travel
uniform vec4 orbit; // origin in UV space, diameter in screen heights, inclination
uniform vec2 aim;
uniform sampler2D noiseMap;
out vec4 fragment;
const float tau = 6.2831853;
const vec3 gold = vec3(.82,1.,.32);
const vec3 blue = vec3(.27,.65,1.);
const vec3 ice = vec3(.83,.94,1.);
const vec3 violet = vec3(.56,.37,1.);
mat2 rot(float a) { return mat2(cos(a),sin(a),-sin(a),cos(a)); }
float band(float x, float width) { float s=x/width; return 1./(1.+s*s); }
float noise(vec2 p) { return texture(noiseMap,p/256.).x; }
float clouds(vec2 p) {
  float a=noise(p);
  float b=noise(p*2.15+vec2(23.62,4.7));
  return .49*a+.28*b+.15*noise(p*4.76)+.08*noise(p*9.);
}

// Polar coordinates unwrap an inclined, warped disc. Differential orbital
// speeds shear the cloud texture into narrow continuous filaments.
vec3 galaxy(vec2 q,float t,float flight) {
  q = rot(-orbit.w)*q;
  q.y -= .044*sin(q.x*4.+t*.08) + .09*q.x*q.x;
  vec2 p = vec2(q.x,q.y/mix(.31,.9,flight));
  float r = length(p);
  float a = atan(p.y,p.x);
  float d = r - .585;
  vec2 direction = rot(t*.065 - 1.3*r) * (p/max(.01,r));
  vec2 uv=vec2(8.*direction.x+3.*direction.y+8.*r,78.*r+2.*direction.x);
  float clump=clouds(direction*3.2+r*6.);
  float swirl=clouds(uv+vec2(4.*clump,t*.17));
  float thread=noise(vec2(uv.x,uv.y*5.5+5.*clump));
  float fire=.45*clump+.55*swirl;
  float stream=sin(106.*r+8.*swirl+3.*cos(a*3.-t*.2));
  float filament=pow(max(0.,stream),10.)*(.25+thread);
  vec3 gas=mix(blue*.87 + .13*violet, gold, smoothstep(-.05,.10,.7-r+.065*direction.x));
  gas=mix(gas,ice,.65*smoothstep(.57,.84,fire));
  float mist=band(d,.23)*(.35+fire)*max(0.,fire-.18)*.42;
  float arc=band(d,.069)*pow(max(0.,fire),3.)*(1.9+thread*4.2);
  float threads=(.17*filament+.13*thread*thread)*band(d,.12);
  float ribbon=band(d+.021+.014*cos(2.*a-t*.3),.0027);
  float streak=band(d-.041+.024*sin(3.*a+t*.12),.0014);
  vec3 col=gas*(mist+arc+threads);
  col+=ice*(.085+.54*fire)*ribbon + gold*.53*streak*swirl;
  col+=violet*band(d-.22,.13)*pow(clump,3.)*.52;
  col+=gold*band(d+.06,.1)*.18;
  return col;
}

// Perspective projection onto the inside of a cylindrical data bus.
// Offset each radial strip independently so bright packets cross the rims.
vec3 tunnel(vec2 p,float t,float flight) {
  float r=max(.001,length(p));
  float z=.265/r;
  float a=atan(p.y,p.x)/tau+.5;
  float turn=a+.092*flight+.026*z;
  float depth=z+flight*4.2+t*.05;
  float lane=floor(turn*384.);
  float seed=noise(vec2(lane,.5));
  float ramp=fract(depth*(.58+seed)+seed*31.);
  float groove=abs(fract(turn*384.)-.5);
  float beam=band(groove,.1)*pow(ramp,8.)*(.15+seed*3.);
  vec3 hue=mix(blue,gold,smoothstep(.22,.69,seed));
  vec3 col=hue*(beam+pow(seed,7.)*band(groove,.045)*.68);
  float aTile=fract(turn*48.);
  float zTile=fract(depth*2.);
  float row=abs(zTile-.5);
  float cut=step(.024,aTile)*step(aTile,.976);
  float metal=.24*band(row-.2,.052)+.44*band(row-.12,.014)+.14*band(row-.29,.01);
  float key=sin(12.*turn*tau+floor(depth*2.));
  col+=ice*cut*(.24+.19*key)*metal;
  col+=mix(gold,ice,seed)*cut*(band(row-.17,.003)*.65+band(row-.33,.011)*.22);
  col+=ice*cut*band(row-.39,.011)*step(.72,seed);
  float gates=abs(fract(depth*.72)-.5);
  float ring=band(gates,.007)+.15*band(gates,.04);
  col+=gold*ring*(.28+seed)*step(.07,fract(turn*12.));
  col+=ice*band(gates-.014,.0018);
  col*=smoothstep(.012,.115,r)*(.56+.44*smoothstep(.2,.8,r));
  col+=blue*.12*band(r-.32,.28);
  col+=gold*band(r,.10)*.77+ice*band(r,.038)*1.32+ice*band(r,.014)*3.;
  return col;
}

void main(){
  vec2 uv=gl_FragCoord.xy/view.xy;
  float aspect=view.x/view.y;
  float t=view.z;
  float f=view.w;
  vec2 q=(uv-orbit.xy)*vec2(aspect,1.);
  vec2 p=(uv-.5)*vec2(aspect,1.);
  float warp=smoothstep(.18,.52,f)*(1.-smoothstep(.55,.79,f));
  float exitLight=smoothstep(.5,.67,f);
  vec2 vanishing=warp*(vec2(.082*sin(12.*f),.044*cos(f*13.)) + (aim-.5)*.084);
  vec2 sky=p+vec2(t*.012,-.2*t*.01);
  float vapor=clouds(sky*3.4);
  vec3 col=vec3(.012,.017,.024)+mix(violet,blue,vapor)*.034*pow(1.7*vapor,2.);
  if (f<.41) {
    vec2 g=q/max(.12,orbit.z);
    col+=galaxy(g,t,smoothstep(.03,.29,f))*(1.-smoothstep(.25,.41,f));
    col+=vec3(.36,.6,.25)*band(length(g),.34)*.29;
    float shade=aspect>.96?smoothstep(.17,.65,uv.x):1.-smoothstep(.43,.69,uv.y);
    col*=mix(mix(.13,1.,shade),1.,smoothstep(.0,.21,f));
  }
  if(f>.16 && f<.77) {
    float weight=smoothstep(.16,.33,f)*(1.-smoothstep(.57,.77,f));
    vec2 ray=p-vanishing;
    col=mix(col,tunnel(ray,t,f),weight);
    col+=ice*band(length(ray),.04+.3*exitLight)*1.11*band(f-.595,.041);
  }
  if(f>.54) {
    float spoke=sin(4.5*p.x-.31*t)*.084;
    float y=p.y+spoke-.11;
    float mist=clouds(vec2(2.4*p.x+t*.015,8.*y));
    col+=(blue*.65+violet*.35)*pow(mist,2.)*band(y,.22)*.45*exitLight;
    col+=gold*.072*band(length(p-vec2(0.,.11)),.35)*exitLight;
  }
  col+=.014*(noise(gl_FragCoord.xy)-.5);
  fragment=vec4(1.-exp(-col),1.);
}
