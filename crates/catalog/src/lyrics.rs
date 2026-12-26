//! Words for the catalog's songs, by title. The instrumental acts have none, so their Lyrics tab is disabled.

pub fn lyrics(title: &str) -> Option<&'static str> {
    LYRICS.iter().find(|(song, _)| *song == title).map(|(_, words)| *words)
}

pub const LYRICS: &[(&str, &str)] = &[
    // The Night Porters: Lobby Music
    (
        "Key Card",
        "Red light, red light, green
You try the door again like it might have changed its mind
Four floors of carpet the colour of machine
And somebody's breakfast tray, half resigned

Swipe it slow, swipe it slow
The night knows your name but it won't let go",
    ),
    (
        "Service Lift",
        "I have carried your cases and carried your wine
I have carried your secrets from seven to nine
There's a mirror up front where the paying guests ride
There's a bulb and a bucket on my side

Going up with the linen
Going down with the bread
I know every word that the walls never said",
    ),
    (
        "Room 309 Again",
        "Same week in November, same window ajar
Same single whisky sent up from the bar
You sign with a flourish, you never look round
You hang up your coat and you don't make a sound

Three-oh-nine again
I leave the lamp on, now and then",
    ),
    (
        "Do Not Disturb",
        "There's a sign on the handle that's been there since May
It has started to curl, it has faded to grey
And I walk past it softly, I walk past it slow
With the kind of a question you can't ask, you know

Do not disturb, do not disturb
There's a light under the door
That wasn't there before",
    ),
    (
        "Late Checkout",
        "Give me one more hour, the taxi can wait
The train can go on being beautifully late
There's sun on the ceiling, there's nobody new
And the key's on the table for somebody who

Isn't us, isn't us
Till noon it isn't us",
    ),
    // Continental
    (
        "Bread Roll",
        "You took two and you wrapped them in a napkin for the train
You looked me in the eye and took another one again
I never saw a thing, I was polishing a spoon
Bon voyage, my darling, come and steal from us soon",
    ),
    (
        "Tiny Jam",
        "Tiny jam, tiny jam
Apricot or strawberry, that's the kind of man I am
Forty little lids going pop, pop, pop
And nobody's asking for the morning to stop",
    ),
    (
        "Wake-Up Call",
        "Good morning, it's six, you asked me to ring
It's raining in Leith and the gulls want to sing
You said thank you, you said it so clear
Like you thought there was somebody else on here

I've got ninety more numbers to dial before day
And I'll say it to each of them just the same way",
    ),
    (
        "Left Luggage",
        "One brown suitcase, no name on the tag
One umbrella leaning on a carrier bag
I've kept them for years in the room by the stair
In case you come back and you're wondering where

Everything you left, I left it alone
Everything you lost has a shelf of its own",
    ),
    // Mira Okonedo: Six Strings Short
    (
        "Borrowed",
        "This is not my harp, this is not my chair
This is somebody's cardigan slung over there
I play round the gaps like a step on the stair
That you learn not to use, that you know isn't there

Borrowed, borrowed
I'll have it back tomorrow",
    ),
    (
        "Hollow Tuning",
        "Take the A down to where the river begins
Take the weight off the wood, let the weather come in
If it buzzes, it buzzes; if it holds, let it hold
There's a note under this one a hundred years old

Lower, lower
Let it go slower",
    ),
    (
        "Salt on the Sill",
        "My mother put salt on the sill of the door
I never once asked what the salt was for
I live up nine storeys, there's nothing to fear
And I've salt on my fingers this time every year",
    ),
    (
        "Aunt Ada",
        "Aunt Ada had opinions on the way to peel a yam
On the church, on the council, on the kind of girl I am
She'd sit with her shoes off and sing out of time
And every last wrong note's a favourite of mine",
    ),
    (
        "Give It Back",
        "I polished the pillar, I wound every pin
I wrote you a letter and folded it in
Six strings are still missing, I kept it that way
You learn to love silence by learning to play

So give it back, give it back
With the gold going black
With the song that I found in the crack",
    ),
    // Warm Side of the Glass
    (
        "Condensation",
        "I drew you a house on the window in steam
With smoke from the chimney and light in between
By the time you looked over, the roof had come down
And a river was running all over the town",
    ),
    (
        "Kettle",
        "Put the kettle on, put the day away
There is nothing on fire that won't burn till Monday
Two cups on the counter, one chipped at the rim
And I know which is yours, so I fill it to the brim",
    ),
    (
        "Your Coat, My Chair",
        "Your coat's on my chair like it's thinking it through
It has kept both its shoulders the way that you do
I could hang it up, I could call you to say
But it's keeping me company most of the day

Stay, stay
You can stay as long as the coat does",
    ),
    (
        "Porch Light",
        "I'll leave the porch light burning low
You don't have to come in, but I'll let you know
There's a step that's loose and a dog that's kind
And a plate in the oven, if you change your mind",
    ),
    // Lucía Ferrán: Match Point
    (
        "Topspin",
        "You came in flat and you came in fast
I've been reading your wrist since the second you passed
Oh, you think it's going long, but watch it fall
Topspin, baby, that's the art of it all

Dip, dip, down on the line
You were almost out and then you were mine",
    ),
    (
        "Deuce",
        "Forty and forty, we're level again
I say it's over, you say when
Two to win and nobody can
Deuce with you is my only plan",
    ),
    (
        "Net Cord",
        "It hit the tape and it thought about it
I held my breath, I could've shouted
Your side, my side, nobody's call
All of my luck in the lean of a ball",
    ),
    (
        "Doble Falta",
        "Primera a la red, la segunda también
Te lo dije mal y lo dije otra vez
Doble falta, qué le voy a hacer
Si me tiembla la mano cuando te voy a ver

Otra pelota, dame otra más
Que esta la guardo y no la vuelvo a fallar",
    ),
    (
        "Cambio de Lado",
        "Ahora el sol me da de frente a mí
Ahora entiendo lo que no te vi
Cambio de lado, cambio de piel
Lo que era tuyo me toca también",
    ),
    // Verano en Bucle
    (
        "Persiana",
        "Baja la persiana, que entre solo un hilo
De luz en la mesa, de calle en vilo
Son las cuatro y nadie va a llamar
El verano entero cabe en este bar",
    ),
    (
        "Horchata",
        "Horchata fría, silla de metal
Tu risa y la mía haciendo de coral
Se nos derrite la tarde en la mano
Pídeme otra, que invita el verano",
    ),
    (
        "Siesta Rota",
        "Una moto, un perro, un vecino, un tambor
Me han roto la siesta, me han roto el calor
Y soñaba contigo, qué casualidad
Que abro los ojos y ya no estás",
    ),
    (
        "Última Playa",
        "Quedan dos sombrillas y un cubo sin dueño
Queda en la toalla la forma del sueño
Última playa antes de volver
Deja que el agua nos borre los pies

Y si preguntan, di que no hay más
Que septiembre empieza donde acaba el mar",
    ),
    // Harrow & Vane: Spire Season
    (
        "Gilt and Copper",
        "Gilt and copper, rope and stone
I've a friend up here who turns alone
He's faced each wind since eighteen-nine
And never said which one was fine",
    ),
    (
        "Due West",
        "Due west, due west, with the rain in his beak
He's told the same story since Tuesday week
The farmers look up and the farmers look down
And there's hay coming in on the far side of town",
    ),
    (
        "Ladder Song",
        "One foot, one hand, one foot again
Don't look at the river, don't count to ten
There's bread in my pocket and wind in my sleeve
And you can't see your troubles from up here, I believe",
    ),
    (
        "The Rooster at St Anne’s",
        "The rooster at St Anne's has a hole in his side
From a boy with a rifle the summer he lied
The boy is a grandfather, quiet and grey
He climbed up to mend it on Saturday

Turn, old bird, turn
There's nothing so broken it can't take a burn
Of solder and patience, and both of us learn",
    ),
    // Field Repairs
    (
        "Baler Twine",
        "The gate's tied with twine and the bumper is too
My boots and my trousers, and one time a shoe
If the heavens should open and split at the line
There'll be somebody up there with baler twine",
    ),
    (
        "Gatepost",
        "I'll meet you at the gatepost where the bus used to turn
With the lichen and the initials and the edges of the fern
You said you'd be a minute and that's thirty years this May
And the post is leaning over but it's leaning in your way",
    ),
    (
        "Long Acre",
        "Walk me down the long acre, slow
Where the grass between the road and the hedgerow grows
It belongs to nobody, so it's yours and it's mine
From the bend in the river to the county line",
    ),
];
