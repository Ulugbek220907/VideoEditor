document.addEventListener('DOMContentLoaded', async () => {
    await Auth.init();
    Player.init();
    Router.init();
});
