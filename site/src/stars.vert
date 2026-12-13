#version 300 es
precision highp float;
layout(location=0) in vec2 last;
layout(location=1) in vec2 next;
uniform vec4 view;
uniform vec4 orbit;
uniform vec2 aim;
uniform vec4 form; // time eased, physical pixel scale, pointer strength, turn
out vec4 tint;
const float tau=6.2831853;
float rand(float x){
  vec3 p = fract(vec3(x)*vec3(.1031,.1030,.0973));
  p += dot(p,p.yzx+33.33);
  return fract((p.x+p.y)*p.z);
}
mat2 rot(float a){return mat2(cos(a),sin(a),-sin(a),cos(a));}
void main() {
  float id=float(gl_VertexID);
  float a=rand(id+.1), b=rand(id+3.83), c=rand(id+38.5), w=rand(id+13.9);
  float t=view.z;
  float f=view.w;
  float aspect=view.x/view.y;
  vec2 bounds=vec2(aspect,1.);
  vec3 lime=vec3(.76,1.,.21);
  vec3 white=vec3(.86,.95,1.);
  vec3 cold=vec3(.24,.56,1.);
  vec3 color=mix(cold,white,b);
  float alpha=.7;
  float size=1.+1.8*pow(w,5.);
  float flight=smoothstep(.02,.31,f);
  vec2 xy;
  // A diffuse cluster, a tightly wound accretion disc, and background stars.
  float radius=.59+(b-.5)*(.022+.53*c*c);
  float phi=tau*a + (.54+t*.055)/radius + f*2.1 +form.w;
  float elevation=(w-.5)*(.004+.18*c*c);
  vec3 ring=vec3(cos(phi)*radius,elevation,sin(phi)*radius);
  float slope=mix(.31,.95,flight);
  ring.y+=ring.z*slope+.044*sin(ring.x*4.+t*.08)+.09*ring.x*ring.x;
  xy=rot(orbit.w)*ring.xy*orbit.z;
  xy+=(orbit.xy-.5)*bounds;
  alpha=(.11+.62*pow(w,3.))*(.6+.4*sin(phi*6.+t+2.*b));
  color=mix(lime,white,.16+w*.82);
  if(radius>.65) color=mix(cold,white,c);
  if(c>.855){
    xy=vec2(a-.5,b-.5)*bounds*1.22;
    xy+=(aim-.5)*.035*w+vec2(sin(t*.12+b*15.),cos(t*.16+a*12.))*.019;
    alpha=(.07+.22*w)*(.73+.27*cos(12.*a+t*(.4+1.6*w)));
    if(w>.975){size+=3.; alpha*=2.;}
  }
  float shade=aspect>.96?smoothstep(-.34,.10,xy.x/aspect):1.-smoothstep(-.11,.21,xy.y);
  alpha*=mix(.12,1.,shade);
  // A second perspective projection takes over as the camera passes the iris.
  float travel=smoothstep(.18,.42,f);
  float depth=fract(w-2.85*f-t*.034);
  float lens=.06+depth*1.14;
  vec2 cylinder=rot(phi+depth*.75)*vec2((.016+.31*b*b)/lens,0.);
  cylinder+=vec2(.082*sin(12.*f),.044*cos(f*13.))+(aim-.5)*.084;
  xy=mix(xy,cylinder,travel);
  size=mix(size,clamp(.77/lens,1.,6.),travel);
  alpha=mix(alpha,.17+.62*pow(b,8.),travel);
  // The travelling points decelerate into the contours of the message.
  float gather=smoothstep(.54+.08*a,.75+.055*w,f);
  if(f>.54){
    vec2 dest=mix(last,next,form.x);
    float z=(c-.5)*.08;
    dest*=1.+z*(.45+.22*sin(t));
    dest.y+=.115;
    dest+=z*(aim-.5)*form.z;
    dest+=vec2(cos(t*.55+10.*a),sin(t*.72+w*10.))*(.0011+.0035*b*b);
    vec2 delta=dest-(aim-.5)*bounds;
    float field=exp(-dot(delta,delta)/.006)*form.z;
    dest+=normalize(delta+vec2(.0001))*field*(.03+.09*w);
    vec3 glyph=mix(lime,white,.36+.56*smoothstep(-.09,.22,dest.y));
    if(c>.875) glyph=mix(cold,white,b);
    float strength=(.25+.46*w)*mix(.82,1.4,smoothstep(.72,1.54,aspect));
    if(c>.94) {
      dest=(vec2(b,a)-.5)*bounds*1.35;
      dest+=vec2(.07*cos(t*.23+w*tau),.2*sin(4.*dest.x+t*.17)+.08);
      strength=.09+.4*w*w;
    }
    xy=mix(xy,dest,gather)+vec2(cos(phi),sin(phi))*.16*sin(gather*3.14159);
    alpha=mix(alpha,strength,gather);
    color=mix(color,glyph,gather);
    size=mix(size,(1.21+1.31*b)*mix(.72,1.25,smoothstep(.44,1.48,aspect)),gather);
  }
  gl_Position=vec4(2.*xy/bounds,0.,1.);
  if(a>.998){ size*=4.; alpha*=1.32; }
  gl_PointSize=clamp(size*form.y,1.,24.);
  tint=vec4(color,alpha);
}
