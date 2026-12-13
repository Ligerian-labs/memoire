#version 300 es
precision highp float;
in vec4 tint;
out vec4 fragment;
void main(){
  vec2 p = gl_PointCoord-.5;
  float r = dot(p,p);
  float d = max(0.,1.-4.*r);
  fragment=vec4(tint.rgb*tint.a*d*d,1.);
}
