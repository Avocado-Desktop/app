// Written for the tests. It has the shape of YouTube's player script and none of its code.
var _yt_player={};(function(g){var window=this;
var names,reverse,rotate,signText,Codec,codec,timing,build,loop,shared,started,local;
names="alr{yes{n{get{path".split("{");
// Never needed, and must not run
started=window.launch("everything");
var page=document.createElement("div");
var shadowed=window.explode();
g.unrelated=function(){return shadowed};
g.Failure=class extends Error{constructor(a){super(a);this.name="Failure"}};
function pad(a){return a+"!"}
reverse=function(a){return a.split("").reverse().join("")};
// These two refer to each other
rotate=function(a,b){return b?signText(a,b-1):a};
signText=function(a,b=2){return rotate(a.slice(1)+a[0],b)};
g.Codec=class{constructor(a){this.text=a}};
g.short=g.Codec.prototype;
g.short.flip=function(){return reverse(this.text)};
g.short.padded=function(){return pad(this.flip())};
g.other=function(){return g.unrelated()};
// Not safe to evaluate, but referred to; an empty object has to do
shared=new g.Codec(g.other());
g.Url=class{constructor(a){const b=a.indexOf("?");this.path=a.slice(0,b);this.values={};
for(const c of a.slice(b+1).split("&")){const [d,e]=c.split("=");this.values[d]=decodeURIComponent(e)}this.done=!1}
set(a,b){this.values[a]=b}
get(a){this.finish();return this.values[a]||null}
clone(){throw new g.Failure("not to be called")}
finish(){if(!this.done){this.done=!0;const shadowed=this.values[names[2]];if(shadowed==="stuck")for(;;);
if(shadowed==="broken")throw new g.Failure("told to");
this.values.n=new g.Codec(shadowed).padded()}}};
g.config=function(){return{playbackContext:{signatureTimestamp:20001}}};
timing=function(a){const b=a||{};return{b:b,contentPlaybackContext:{signatureTimestamp:20001}}};
// Looks like the one below, but doesn't mark the address
loop=function(a,b="",c=""){a=new g.Url(a,!0);a.set("no","yes");return a};
build=function(a,b="",c=""){a=new g.Url(a,!0);a.set("alr","yes");c&&!shared.text&&a.set(b,encodeURIComponent(signText(c)));return a};
for(;;){}
})(_yt_player);
