<?php
// Tells the cache of nginx about a change. The plugin Nginx Helper does more, and has to
// be loaded from wordpress.org. After the answer has gone out, this asks for the page of
// the post and for the list, past the cache, and nginx keeps what it gets then.
add_action('transition_post_status', function ($new, $old, $post) {
    static $posts = [];
    if ($new !== 'publish' && $old !== 'publish') {
        return;
    }
    if (!$posts) {
        add_action('shutdown', function () use (&$posts) {
            if (function_exists('fastcgi_finish_request')) {
                fastcgi_finish_request();
            }
            foreach (array_unique([...array_map('get_permalink', $posts), home_url('/')]) as $address) {
                wp_remote_get('http://web' . wp_parse_url($address, PHP_URL_PATH), [
                    'headers' => ['Host' => 'localhost:4911', 'X-Refresh' => 'only-for-this-benchmark'],
                ]);
            }
        });
    }
    $posts[$post->ID] = $post->ID;
}, 10, 3);
